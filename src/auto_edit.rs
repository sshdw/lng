//! Cross-app replacement is opt-in. The callbacks do not translate keys,
//! store characters, or read mouse coordinates. The keyboard hook counts a
//! typing run (with an idle timeout) and schedules a Space check; Pause/Break
//! queues a manual check for the word immediately before the caret. A minimal
//! mouse hook resets the run and serial on button/wheel events so a click or
//! caret move cannot leave a stale count. Only the UI Automation worker can
//! inspect an actual word and its bounded context, after verifying the editor.
//! Requests are invalidated by further typing, mouse input, or focus changes.
use crate::edit_guard::{
    self, CueKind, CueRequest, ReadbackVerdict, SurfaceCaps, SurfaceKey, SurfaceKind,
    UiaControlKind, UiaEditability,
};
use crate::{correction, focus_track as focus, glass, present, switch_layout};
use std::cell::Cell;
use std::sync::atomic::{
    AtomicBool, AtomicUsize, Ordering, Ordering::*,
};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End as END, TextPatternRangeEndpoint_Start as START,
    TextUnit_Character as CHAR, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_IsReadOnlyAttributeId, UIA_TextPatternId, UIA_ComboBoxControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// High bit of the UIA_CORRECT WPARAM marks a manual Pause/Break request.
/// `focus_track::post_correction` and `message_loop` pass the full usize
/// through WPARAM/msg.wParam.0, so no focus_track change is needed.
const MANUAL_BIT: usize = 1usize << (usize::BITS - 1);
const MAX_TOKEN: usize = 33;
const CONTEXT_CHARS: i32 = 160;
const MAX_READ: i32 = 200;
const MAX_AGE: Duration = Duration::from_millis(500);
/// Total initial retry sleep is 40 ms (4 + 12 + 24), leaving the UIA worker
/// free to handle newer classification jobs well before the 80 ms pill hide
/// timer. Synchronous UIA text readback reuses the same 4 + 12 + 24 ms
/// schedule (40 ms max), so the UIA worker sleeps at most ~80 ms total on a
/// verified edit. Retries run only when UIA state was incomplete
/// (`Attempt::Retry`, before any write).
const RETRY_MS: [u64; 3] = [4, 12, 24];
/// Native Edit/RichEdit messages normally complete immediately; cap each
/// synchronous message so an unresponsive host cannot stall the UIA worker.
const NATIVE_MSG_TIMEOUT_MS: u32 = 30;
/// EM_STOPGROUPTYPING = WM_USER + 88 (0x0458). The `windows` crate feature
/// set does not include Win32_UI_Controls_RichEdit, so the documented value
/// is declared locally. Plain Edit controls ignore it; RichEdit separates the
/// single replacement from the user's typing group so Undo stands alone.
const EM_STOPGROUPTYPING: u32 = 0x0458;
/// Bounded native readback window. Longer documents fall back to a single
/// UIA TextPattern tail read instead of requesting an unbounded buffer.
const NATIVE_READBACK_CAP: usize = 1024;
const MOD_CTRL: u8 = 1;
const MOD_ALT: u8 = 2;
const MOD_SHIFT: u8 = 4;
const MOD_WIN: u8 = 8;
/// A gap between counted keys longer than this starts a new typing run.
/// Tradeoff: generous enough for normal typing pauses, short enough that a
/// stale count cannot survive a click, caret move, or context switch.
const RUN_IDLE_GAP_MS: u64 = 1_500;
/// A Space this long after the last counted key is ignored as a stale run.
const SPACE_MAX_AGE_MS: u64 = 2_000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}
fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

#[derive(Clone, Copy)]
struct Check {
    /// Base serial with the manual bit clear; compared against `SERIAL`.
    serial: usize,
    manual: bool,
    root: usize,
    input: usize,
    layout: usize,
    /// Typed character count for automatic checks; 0 for manual checks.
    count: i32,
    at: Instant,
}
static SERIAL: AtomicUsize = AtomicUsize::new(0);
const LNG_INPUT: usize = 0x4c4e4738;
static PENDING: Mutex<Option<Check>> = Mutex::new(None);
/// Numeric typing-session prior only. Context text is never retained.
static SESSION: Mutex<Option<correction::Session>> = Mutex::new(None);
/// Surfaces whose post-write readback failed are skipped for this enabled
/// session. Keys hold only bounded class/process/root identity, never text.
static QUARANTINE: Mutex<edit_guard::Quarantine> = Mutex::new(edit_guard::Quarantine::new());
/// At most one layout-confirmation worker may be alive at a time.
static LAYOUT_CONFIRM_BUSY: AtomicBool = AtomicBool::new(false);
thread_local! {
    static KEY_HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static MOUSE_HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static LENGTH: Cell<u8> = const { Cell::new(0) };
    static LAST_KEY_MS: Cell<u64> = const { Cell::new(0) };
    static MODS: Cell<u8> = const { Cell::new(0) };
}

fn bump_serial() -> usize {
    let mut cur = SERIAL.load(Relaxed);
    loop {
        let next = cur.wrapping_add(1) & !MANUAL_BIT;
        match SERIAL.compare_exchange_weak(cur, next, AcqRel, Relaxed) {
            Ok(_) => return next,
            Err(actual) => cur = actual,
        }
    }
}
fn wire_serial(serial: usize, manual: bool) -> usize {
    if manual {
        serial | MANUAL_BIT
    } else {
        serial & !MANUAL_BIT
    }
}
fn unwire_serial(wire: usize) -> (usize, bool) {
    (wire & !MANUAL_BIT, wire & MANUAL_BIT != 0)
}
fn modifier_bit(vk: u32) -> u8 {
    match vk {
        0x11 | 0xa2 | 0xa3 => MOD_CTRL,  // VK_CONTROL, L/R
        0x12 | 0xa4 | 0xa5 => MOD_ALT,   // VK_MENU, L/R
        0x10 | 0xa0 | 0xa1 => MOD_SHIFT, // VK_SHIFT, L/R
        0x5b | 0x5c => MOD_WIN,          // VK_LWIN, VK_RWIN
        _ => 0,
    }
}
fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}
fn async_mods() -> u8 {
    let mut m = 0;
    if held(VK_CONTROL) || held(VK_LCONTROL) || held(VK_RCONTROL) {
        m |= MOD_CTRL;
    }
    if held(VK_MENU) || held(VK_LMENU) || held(VK_RMENU) {
        m |= MOD_ALT;
    }
    if held(VK_SHIFT) || held(VK_LSHIFT) || held(VK_RSHIFT) {
        m |= MOD_SHIFT;
    }
    if held(VK_LWIN) || held(VK_RWIN) {
        m |= MOD_WIN;
    }
    m
}
fn current_mods() -> u8 {
    MODS.with(|m| m.get()) | async_mods()
}
fn session_prior() -> f32 {
    SESSION
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.prior()))
        .unwrap_or(0.0)
}
fn observe(context_before: &str, output_token: &str) {
    if let Ok(mut g) = SESSION.lock() {
        g.get_or_insert_with(correction::Session::default)
            .observe(context_before, output_token);
    }
}

fn run_should_reset(last_key_ms: u64, now_ms: u64, gap_ms: u64) -> bool {
    last_key_ms == 0 || now_ms.saturating_sub(last_key_ms) > gap_ms
}
fn space_run_fresh(last_key_ms: u64, now_ms: u64) -> bool {
    last_key_ms != 0 && now_ms.saturating_sub(last_key_ms) <= SPACE_MAX_AGE_MS
}
fn next_run_count(count: u8, last_key_ms: u64, now_ms: u64) -> u8 {
    let base = if run_should_reset(last_key_ms, now_ms, RUN_IDLE_GAP_MS) {
        0
    } else {
        count
    };
    base.saturating_add(1)
}
fn mouse_resets_run(msg: u32) -> bool {
    matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_MBUTTONDOWN
            | WM_MBUTTONUP
            | WM_XBUTTONDOWN
            | WM_XBUTTONUP
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
    )
}
/// Lock-free hook-thread run reset; serial invalidation drops any pending
/// correction without touching the UIA worker or a mutex on the hook path.
fn reset_run() {
    LENGTH.set(0);
    LAST_KEY_MS.set(0);
    bump_serial();
}

pub fn cancel() {
    reset_run();
}
/// Enabling installs (or replaces) both the keyboard and mouse low-level hooks;
/// disabling removes both and clears the numeric session prior.
pub fn enable(on: bool) {
    cancel();
    MODS.set(0);
    if let Ok(mut quarantine) = QUARANTINE.lock() {
        quarantine.clear();
    }
    if !on {
        crate::personal_host::revoke_feedback();
        if let Ok(mut g) = SESSION.lock() {
            *g = None;
        }
    }
    unsafe {
        if let Some(h) = KEY_HOOK.take() {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Some(h) = MOUSE_HOOK.take() {
            let _ = UnhookWindowsHookEx(h);
        }
        if on {
            let inst = GetModuleHandleW(PCWSTR::null())
                .ok()
                .map(|v| HINSTANCE(v.0));
            KEY_HOOK.set(SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), inst, 0).ok());
            MOUSE_HOOK.set(SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), inst, 0).ok());
        }
    }
}

/// Any mouse button or wheel event ends the current typing run. The callback
/// stores no coordinates, never swallows input, and returns immediately.
unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == 0 && mouse_resets_run(wp.0 as u32) {
        reset_run();
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == 0 {
        let event = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if event.dwExtraInfo == LNG_INPUT && event.flags.contains(LLKHF_INJECTED) {
            return CallNextHookEx(None, code, wp, lp);
        }
        let vk = event.vkCode;
        let bit = modifier_bit(vk);
        let msg = wp.0 as u32;
        if matches!(msg, WM_KEYUP | WM_SYSKEYUP) {
            if bit != 0 {
                MODS.set(MODS.get() & !bit);
            }
            return CallNextHookEx(None, code, wp, lp);
        }
        if !matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
            return CallNextHookEx(None, code, wp, lp);
        }
        if bit != 0 {
            MODS.set(MODS.get() | bit);
        }
        let mods = current_mods();
        let combo = mods & (MOD_CTRL | MOD_ALT | MOD_WIN) != 0;
        // Feedback barrier: paste shortcuts and non-LNG injected input can
        // change text without an explicitly typed replacement. Lock-free
        // atomic only; the hook never blocks or stores text.
        if (vk == 0x56 && mods & MOD_CTRL != 0)
            || (vk == 0x2d && mods & MOD_SHIFT != 0)
            || event.flags.contains(LLKHF_INJECTED)
        {
            crate::personal_host::note_paste_or_injection();
        }
        let serial = bump_serial();
        // Every keydown consumes the count, so only the arms below preserve or
        // update it. Arrows, Enter/Tab/Esc/Delete, IME keys and modifier
        // combos leave the run reset to zero and cannot fire on a later Space.
        let count = LENGTH.take();
        let last_key_ms = LAST_KEY_MS.get();
        match vk {
            0x20 => {
                // Space: check words of 1..=33 typed characters that were not
                // left stale by a long pause.
                LAST_KEY_MS.set(0);
                let now = now_ms();
                if !combo
                    && (1..=MAX_TOKEN as u8).contains(&count)
                    && space_run_fresh(last_key_ms, now)
                {
                    queue(serial, count as i32, false);
                }
            }
            0x13 => {
                // VK_PAUSE: opt-in manual check; no modifiers may be held.
                LAST_KEY_MS.set(0);
                if mods == 0 {
                    queue(serial, 0, true);
                }
            }
            0x41..=0x5a | 0x30..=0x39 | 0xba..=0xc0 | 0xdb..=0xde => {
                if !combo {
                    let now = now_ms();
                    LENGTH.set(next_run_count(count, last_key_ms, now));
                    LAST_KEY_MS.set(now);
                } else {
                    LAST_KEY_MS.set(0);
                }
            }
            0x10 | 0xa0 | 0xa1 => {
                // Shift preserves the run count and its last-key timestamp.
                if !combo {
                    LENGTH.set(count);
                } else {
                    LAST_KEY_MS.set(0);
                }
            }
            8 => {
                if !combo {
                    let next = count.saturating_sub(1);
                    LENGTH.set(next);
                    if next == 0 {
                        LAST_KEY_MS.set(0);
                    }
                } else {
                    LAST_KEY_MS.set(0);
                }
            }
            _ => {
                LAST_KEY_MS.set(0);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}
fn queue(serial: usize, count: i32, manual: bool) {
    if manual && (glass::preference(glass::AUTO) != 1 || current_mods() != 0) {
        return;
    }
    unsafe {
        let root = GetForegroundWindow();
        let Some(input) = focus::foreground_input(root) else {
            return;
        };
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(input, None)).0 as usize;
        if !matches!(layout as u16, 0x409 | 0x419) {
            return;
        }
        if let Ok(mut slot) = PENDING.try_lock() {
            *slot = Some(Check {
                serial,
                manual,
                root: root.0 as usize,
                input: input.0 as usize,
                layout,
                count,
                at: Instant::now(),
            });
            focus::post_correction(wire_serial(serial, manual));
        }
    }
}
impl Check {
    fn root(self) -> HWND {
        HWND(self.root as _)
    }
    fn input(self) -> HWND {
        HWND(self.input as _)
    }
    /// Stop/abort checks shared by readback and post-request layout
    /// confirmation: the current serial (invalidated by any new key, mouse
    /// event, focus change, cancel or disable), request age, foreground root,
    /// foreground input, and physically held modifier/button state.
    fn valid_context(self) -> bool {
        unsafe {
            SERIAL.load(Acquire) == self.serial
                && self.at.elapsed() < MAX_AGE
                && GetForegroundWindow() == self.root()
                && focus::foreground_input(self.root()) == Some(self.input())
                && ![
                    VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON,
                ]
                .iter()
                .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
        }
    }
    /// Before the layout request, also require the original layout to still
    /// be active. After posting the request the target layout is expected to
    /// change, so confirmation uses `valid_context` plus an injected reader.
    fn valid(self) -> bool {
        self.valid_context()
            && unsafe {
                GetKeyboardLayout(GetWindowThreadProcessId(self.input(), None)).0 as usize
                    == self.layout
            }
    }
}

fn class(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { RealGetWindowClassW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase()
}
/// Structural process evidence without elevation: open with
/// PROCESS_QUERY_LIMITED_INFORMATION and read the image basename. Any failure
/// yields None; policy then denies only known-dangerous classes/processes.
unsafe fn process_image(h: HWND) -> Option<String> {
    if h.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        PWSTR(buf.as_mut_ptr()),
        &mut len,
    )
    .is_ok();
    let _ = CloseHandle(handle);
    (ok && len > 0 && len as usize <= buf.len()).then(|| {
        edit_guard::normalize_image_name(&String::from_utf16_lossy(&buf[..len as usize]))
    })
}
fn surface_caps(c: Check) -> SurfaceCaps {
    let root_class = class(c.root());
    let input_class = class(c.input());
    let native_class = input_class == "edit" || input_class.starts_with("richedit");
    let style = if native_class && !c.input().0.is_null() {
        unsafe { GetWindowLongPtrW(c.input(), GWL_STYLE) }
    } else {
        0
    };
    SurfaceCaps {
        root_class,
        input_class,
        root_process: unsafe { process_image(c.root()) },
        input_process: unsafe { process_image(c.input()) },
        control_password: native_class.then_some(style & ES_PASSWORD as isize != 0),
        control_readonly: native_class.then_some(style & ES_READONLY as isize != 0),
    }
}
fn cue_kind(dir: correction::Direction) -> CueKind {
    match dir {
        correction::Direction::ToRu => CueKind::EnToRu,
        correction::Direction::ToEn => CueKind::RuToEn,
    }
}
/// UI-thread gate before the pill paints a verified-edit cue. The cue never
/// outlives its serial, foreground window/input, confirmed target layout or
/// enabled AutoCorrect preference.
pub(crate) fn cue_still_valid(req: &CueRequest) -> bool {
    if glass::preference(glass::AUTO) != 1 {
        return false;
    }
    unsafe {
        if SERIAL.load(Acquire) != req.serial {
            return false;
        }
        let root = HWND(req.root as _);
        let input = HWND(req.input as _);
        if GetForegroundWindow() != root || focus::foreground_input(root) != Some(input) {
            return false;
        }
        if switch_layout::current_layout_for_window(input)
            .is_none_or(|hkl| edit_guard::hkl_low(hkl) != req.target_low)
        {
            return false;
        }
        ![
            VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON,
        ]
        .iter()
        .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
    }
}
fn selection(p: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
    unsafe {
        let ranges = p.GetSelection().ok()?;
        if ranges.Length().ok()? != 1 {
            return None;
        }
        let r = ranges.GetElement(0).ok()?;
        (r.CompareEndpoints(START, &r, END).ok()? == 0).then_some(r)
    }
}
fn matching(a: &IUIAutomation, e: &IUIAutomationElement) -> bool {
    unsafe {
        a.GetFocusedElement()
            .and_then(|n| a.CompareElements(&n, e))
            .is_ok_and(|v| v.as_bool())
    }
}

/// A candidate word must contain at least one alphabetic character. Pure
/// punctuation, ellipsis, bracket, quote, or digit runs are never words.
fn token_has_letter(token: &str) -> bool {
    token.chars().any(char::is_alphabetic)
}

fn corrected_word(
    context_before: &str,
    word: &str,
    dir: correction::Direction,
    prior: f32,
) -> Option<String> {
    if !token_has_letter(word) {
        return None;
    }
    let width = word.encode_utf16().count();
    // Read the effective preference once per correction; this also refreshes
    // the host's cached lookup gate so per-candidate bias_for calls do no
    // registry I/O and only briefly lock the in-memory store.
    let learning_enabled = crate::personal_host::learning_effective();
    let out = if learning_enabled {
        // Coarse context bucket only; raw context is never stored or logged.
        let bucket = crate::personal_host::bucket_for_context(context_before);
        lng_core::correction_context_personal(word, dir, context_before, prior, |candidate| {
            crate::personal_host::bias_for(dir, word, candidate, bucket)
        })?
    } else {
        correction::correction_context(word, dir, context_before, prior)?
    };
    (out.encode_utf16().count() == width).then_some(out)
}

/// Parse a bounded automatic read ending in the typed space (including the
/// Blink nonbreaking space) into the document context and the last `count`
/// characters before the space. The character before the word must be
/// whitespace unless the word begins the bounded text.
fn split_auto(text: &str, count: i32) -> Option<(&str, &str)> {
    let count = usize::try_from(count).ok()?;
    if !(1..=MAX_TOKEN).contains(&count) {
        return None;
    }
    let body = text.strip_suffix([' ', '\u{a0}'])?;
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    if chars.len() < count {
        return None;
    }
    let word_index = chars.len() - count;
    let word_byte = chars[word_index].0;
    let word = &body[word_byte..];
    if word.chars().any(char::is_whitespace) || !token_has_letter(word) {
        return None;
    }
    if word_index > 0 {
        let (prev_byte, _) = chars[word_index - 1];
        let prev = body[prev_byte..].chars().next()?;
        if !prev.is_whitespace() {
            return None;
        }
    }
    Some((&body[..word_byte], word))
}

/// Parse a bounded manual read ending at the caret (no trailing space) into
/// context and the word immediately before the caret. Words longer than 33
/// characters or reads ending in whitespace are rejected.
fn split_manual(text: &str) -> Option<(&str, &str)> {
    if text.chars().last()?.is_whitespace() {
        return None;
    }
    let mut word_start = 0usize;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            word_start = i + c.len_utf8();
        }
    }
    let word = &text[word_start..];
    let n = word.chars().count();
    if !(1..=MAX_TOKEN).contains(&n)
        || word.encode_utf16().count() > MAX_TOKEN
        || !token_has_letter(word)
    {
        return None;
    }
    Some((&text[..word_start], word))
}

fn read_back(manual: bool, count: i32) -> i32 {
    if manual {
        -(CONTEXT_CHARS + MAX_TOKEN as i32 + 2)
    } else {
        -(count.clamp(1, MAX_TOKEN as i32) + CONTEXT_CHARS + 2)
    }
}
fn read_min_chars(manual: bool, count: i32) -> usize {
    if manual {
        2
    } else {
        count.clamp(1, MAX_TOKEN as i32) as usize + 2
    }
}
fn bounded_read_ok(text_chars: usize, at_doc_start: bool, manual: bool, count: i32) -> bool {
    at_doc_start || text_chars >= read_min_chars(manual, count)
}

fn read_at(
    p: &IUIAutomationTextPattern,
    r: &IUIAutomationTextRange,
    c: Check,
) -> Option<(String, bool)> {
    unsafe {
        let right = r.Clone().ok()?;
        if right.MoveEndpointByUnit(END, CHAR, 1).ok()? != 0
            && !right
                .GetText(2)
                .ok()?
                .to_string()
                .chars()
                .all(char::is_whitespace)
        {
            return None;
        }
        let span = r.Clone().ok()?;
        let back = read_back(c.manual, c.count);
        let _ = span.MoveEndpointByUnit(START, CHAR, back).ok()?;
        let s = span.GetText(MAX_READ).ok()?.to_string();
        if s.chars().count() > MAX_READ as usize {
            return None;
        }
        let doc = p.DocumentRange().ok()?;
        let at_doc_start = span.CompareEndpoints(START, &doc, START).ok()? == 0;
        // WinForms can report the requested movement even when the endpoint
        // clamped. Unless the range truly begins at the document start, require
        // real preceding text so the word boundary is observed.
        if !bounded_read_ok(s.chars().count(), at_doc_start, c.manual, c.count) {
            return None;
        }
        Some((s, at_doc_start))
    }
}
enum Attempt {
    Retry,
    Declined,
    TextVerified { manual: bool },
    TextUnverified,
}

pub fn apply(auto: &IUIAutomation, wire: usize) {
    let (serial, manual) = unwire_serial(wire);
    let check = PENDING.lock().ok().and_then(|mut p| {
        if p.as_ref()
            .is_some_and(|c| c.serial == serial && c.manual == manual)
        {
            p.take()
        } else {
            None
        }
    });
    let Some(c) = check else { return };
    if !c.valid() || glass::preference(glass::AUTO) != 1 {
        return;
    }
    let Some((dir, target)) = correction::pair(HKL(c.layout as _)) else {
        return;
    };
    // Single-adapter admission: ownership must resolve solely to the global
    // hook and the pure default-deny capability/process policy must allow the
    // surface. Generic prose surfaces still require the affirmative UIA gate.
    let caps = surface_caps(c);
    let Some(kind) = edit_guard::admitted_surface(&caps) else {
        return;
    };
    let native = matches!(kind, SurfaceKind::NativeEdit | SurfaceKind::NativeRichEdit);
    let key = SurfaceKey::from_caps(c.root, &caps);
    if QUARANTINE.lock().ok().is_some_and(|q| q.contains(&key)) {
        return;
    }
    // The hook runs before the host sees Space (or Pause). Give the
    // application a turn and retry while the accessibility tree catches up.
    // The short total wait keeps this UIA worker responsive to focus-change
    // classification jobs; a successful or declined attempt returns at once,
    // and serial/foreground/layout changes abort on the next validity check.
    for delay in RETRY_MS {
        std::thread::sleep(Duration::from_millis(delay));
        if !c.valid() {
            return;
        }
        match unsafe { attempt(auto, c, dir, native, &key) } {
            Attempt::Retry => continue,
            Attempt::Declined => break,
            Attempt::TextVerified { manual: manual_edit } => {
                // Request the layout only after text readback succeeded. The
                // UIA worker returns immediately after posting and handing
                // confirmation to a single in-flight bounded worker thread;
                // it never sleeps for layout confirmation.
                let target_hkl = target.0 as isize;
                let posted = c.valid()
                    && unsafe {
                        PostMessageW(
                            Some(c.root()),
                            WM_INPUTLANGCHANGEREQUEST,
                            WPARAM(0),
                            LPARAM(target_hkl),
                        )
                        .is_ok()
                    };
                if !posted {
                    break; // text is verified; no false cue
                }
                // Confirmation is decoupled from the UIA worker for every
                // verified edit; manual Pause edits confirm without cue.
                let target_low = edit_guard::hkl_low(target.0 as usize as u32);
                spawn_layout_confirmation(c, target_low, cue_kind(dir), !manual_edit);
                break;
            }
            Attempt::TextUnverified => {
                // Readback mismatch/unavailability: never send a second
                // destructive write; quarantine this surface for the session.
                crate::personal_host::revoke_feedback();
                if let Ok(mut quarantine) = QUARANTINE.lock() {
                    quarantine.insert(key.clone());
                }
                break;
            }
        }
    }
}

struct LayoutConfirmBusy;
impl Drop for LayoutConfirmBusy {
    fn drop(&mut self) {
        LAYOUT_CONFIRM_BUSY.store(false, Ordering::Release);
    }
}

/// Spawn at most one bounded layout-confirmation worker off the UIA worker.
/// Copies only `Check` primitives + target/kind; the busy slot skips rather
/// than queues if a confirmation is already in flight, and the RAII guard
/// resets on every exit path. Worker lifetime is bounded by
/// LAYOUT_CONFIRM_BUDGET_MS (88 ms max sleep) and aborts as soon as
/// serial/focus/foreground context changes. Only a confirmed, still-current
/// automatic edit requests the pill cue; manual edits confirm without cue.
fn spawn_layout_confirmation(c: Check, target_low: u16, kind: CueKind, automatic: bool) {
    if LAYOUT_CONFIRM_BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("lng-layout-confirm".to_string())
        .spawn(move || {
            let _busy = LayoutConfirmBusy;
            let verdict = edit_guard::confirm_layout(
                target_low,
                edit_guard::LAYOUT_CONFIRM_BUDGET_MS,
                || c.valid_context(),
                || switch_layout::current_layout_for_window(c.input()),
                now_ms,
                |ms| std::thread::sleep(Duration::from_millis(ms)),
            );
            let still_current = c.valid_context();
            if edit_guard::confirmation_cue_allowed(verdict, automatic, still_current) {
                present::request_edit_cue(CueRequest {
                    serial: c.serial,
                    root: c.root,
                    input: c.input,
                    target_low,
                    kind,
                });
            }
        });
    if spawned.is_err() {
        LAYOUT_CONFIRM_BUSY.store(false, Ordering::Release);
    }
}

unsafe fn attempt(
    a: &IUIAutomation,
    c: Check,
    dir: correction::Direction,
    native: bool,
    surface: &SurfaceKey,
) -> Attempt {
    unsafe {
        let Ok(e) = a.GetFocusedElement() else {
            return Attempt::Retry;
        };
        // Field identity for feedback: hash the focused UIA element's stable
        // runtime id (fallback to the runtime-id property) without retaining
        // or logging raw element properties. Unavailable identity stays None
        // and fails closed in personal_host (no capture/learning).
        let feedback_surface = crate::personal_host::surface_id(
            c.root,
            c.input,
            &surface.root_class,
            &surface.input_class,
            &surface.process,
            crate::personal_host::uia_element_hash(&e),
        );
        let Ok(kind) = e.CurrentControlType() else {
            return Attempt::Retry;
        };
        let uia_kind = if kind == UIA_EditControlTypeId {
            UiaControlKind::Edit
        } else if kind == UIA_DocumentControlTypeId {
            UiaControlKind::Document
        } else if kind == UIA_ComboBoxControlTypeId {
            UiaControlKind::ComboBox
        } else {
            return Attempt::Declined;
        };
        let host = HWND(focus::element_host(a, &e) as _);
        let host_matches = host == c.input()
            || host == c.root()
            || IsChild(c.input(), host).as_bool()
            || IsChild(host, c.input()).as_bool();
        let password = focus::explicit_password(&e);
        let enabled = e.CurrentIsEnabled().map(|v| v.as_bool()).unwrap_or(false);
        let focused = e.CurrentHasKeyboardFocus().map(|v| v.as_bool()).unwrap_or(false);
        let Ok(pattern) = e.GetCurrentPattern(UIA_TextPatternId) else {
            return Attempt::Retry;
        };
        let Ok(p) = pattern.cast::<IUIAutomationTextPattern>() else {
            return Attempt::Retry;
        };
        let Some(r) = selection(&p) else {
            return Attempt::Retry;
        };
        let control_ro = focus::value_readonly(&e);
        let range_ro = r
            .GetAttributeValue(UIA_IsReadOnlyAttributeId)
            .ok()
            .and_then(|v| focus::explicit_bool(&v));
        // Pre-read safety: non-password, enabled/focused, matching host,
        // editable value/range and writable Chromium combobox value must be
        // established before the bounded (non-destructive) text read.
        let kind_ok = matches!(
            uia_kind,
            UiaControlKind::Edit | UiaControlKind::Document | UiaControlKind::ComboBox
        );
        if !kind_ok
            || password != Some(false)
            || !enabled
            || !focused
            || !host_matches
            || !edit_guard::editable(control_ro, range_ro)
            || (uia_kind == UiaControlKind::ComboBox && control_ro != Some(false))
            || !c.valid()
        {
            return Attempt::Declined;
        }
        let Some((text, at_doc_start)) = read_at(&p, &r, c) else {
            return Attempt::Retry;
        };
        // Non-vacuous affirmative evidence: bounded_range is derived from the
        // bounded read that just returned 1..=MAX_READ units, and
        // collapsed_selection is re-measured against the live selection range
        // instead of being asserted true before reading.
        let collapsed_selection = selection(&p)
            .is_some_and(|now| r.Compare(&now).ok().is_some_and(|v| v.as_bool()));
        let bounded_range =
            edit_guard::bounded_read_evidence(text.chars().count(), MAX_READ as usize);
        let evidence = UiaEditability {
            kind: uia_kind,
            password,
            enabled,
            focused,
            host_matches,
            value_readonly: control_ro,
            range_readonly: range_ro,
            collapsed_selection,
            bounded_range,
        };
        if !edit_guard::uia_edit_allowed(&evidence) || !c.valid() {
            return Attempt::Declined;
        }
        let parsed = if c.manual {
            split_manual(&text)
        } else {
            if !text.ends_with([' ', '\u{a0}']) {
                return Attempt::Retry;
            }
            split_auto(&text, c.count)
        };
        let Some((context, word)) = parsed else {
            return Attempt::Declined;
        };
        if context.is_empty() && !at_doc_start {
            return Attempt::Declined;
        }
        let word_width = word.encode_utf16().count();
        if word_width == 0
            || word_width > MAX_TOKEN
            || (!c.manual && word_width != c.count as usize)
        {
            return Attempt::Declined;
        }
        // Explicit feedback: evaluate the previous verified automatic edit
        // against this later user-driven, valid check before deciding any new
        // correction. This cannot alter readback/layout/cue behavior.
        if c.valid() {
            crate::personal_host::observe_check(
                &feedback_surface,
                context,
                word,
                at_doc_start,
                c.serial,
                now_ms(),
                &crate::personal_host::CheckFlags {
                    check_valid: true,
                    user_driven: true,
                    pasted: false,
                    lng_injected: false,
                    sensitive_surface: false,
                    command_or_code: false,
                },
            );
        }
        let prior = session_prior();
        let Some(corrected) = corrected_word(context, word, dir, prior) else {
            observe(context, word);
            return Attempt::Declined;
        };
        let same = match selection(&p) {
            Some(now) => {
                r.Compare(&now).ok().is_some_and(|v| v.as_bool())
                    && read_at(&p, &now, c).map(|(t, _)| t).as_deref() == Some(text.as_str())
                    && matching(a, &e)
                    && focus::explicit_password(&e) == Some(false)
                    && c.valid()
            }
            None => false,
        };
        if !same {
            observe(context, word);
            return Attempt::Declined;
        }
        let mut out = corrected.clone();
        let units = if c.manual {
            word_width
        } else {
            out.push(' ');
            word_width + 1
        } as u32;
        // Capture the paste/injection barrier BEFORE the write and readback.
        // If Ctrl+V/Shift+Insert/injection lands during readback or before the
        // verified snapshot is stored, the later observation epoch mismatch
        // invalidates the snapshot instead of absorbing the paste.
        let feedback_epoch = crate::personal_host::current_paste_epoch();
        if native && host == c.input() {
            let Some((start, end)) = native_preflight(c, &out, units) else {
                observe(context, word);
                return Attempt::Declined;
            };
            if !c.valid() {
                collapse_if_selected(c, start, end);
                observe(context, word);
                return Attempt::Declined;
            }
            // Single EM_REPLACESEL; whether or not the message reports
            // success, read back the replacement and caret before trusting it.
            let _replaced = native_replace(c, &out);
            match native_readback(a, &p, c, start, end, &out) {
                ReadbackVerdict::Confirmed => {
                    observe(context, &corrected);
                    crate::personal_host::capture_verified_edit(
                        &feedback_surface,
                        context,
                        word,
                        &corrected,
                        dir,
                        !c.manual,
                        c.serial,
                        now_ms(),
                        feedback_epoch,
                    );
                    Attempt::TextVerified { manual: c.manual }
                }
                // Context abort (serial/focus/foreground changed) is not a
                // wrong-write observation: stop without retrying or
                // quarantining, and never post layout/cue.
                ReadbackVerdict::Aborted => {
                    collapse_if_selected(c, start, end);
                    observe(context, word);
                    crate::personal_host::revoke_feedback();
                    Attempt::Declined
                }
                ReadbackVerdict::Mismatch | ReadbackVerdict::Unavailable => {
                    collapse_if_selected(c, start, end);
                    observe(context, word);
                    crate::personal_host::revoke_feedback();
                    Attempt::TextUnverified
                }
            }
        } else {
            if !c.valid() {
                observe(context, word);
                return Attempt::Declined;
            }
            // One serial Shift+Left + Unicode SendInput batch (no clipboard,
            // no Backspace). Never retried, even on a short send count.
            let _sent = replace_unicode(c, &out);
            let verdict = edit_guard::confirm_readback(
                &out,
                edit_guard::READBACK_BUDGET_MS,
                || c.valid(),
                || uia_tail(a, c, out.encode_utf16().count()),
                now_ms,
                |ms| std::thread::sleep(Duration::from_millis(ms)),
            );
            match verdict {
                ReadbackVerdict::Confirmed => {
                    observe(context, &corrected);
                    crate::personal_host::capture_verified_edit(
                        &feedback_surface,
                        context,
                        word,
                        &corrected,
                        dir,
                        !c.manual,
                        c.serial,
                        now_ms(),
                        feedback_epoch,
                    );
                    Attempt::TextVerified { manual: c.manual }
                }
                // Stale context during readback: no retry write, no cue, no
                // quarantine (there is no observed wrong text).
                ReadbackVerdict::Aborted => {
                    observe(context, word);
                    crate::personal_host::revoke_feedback();
                    Attempt::Declined
                }
                ReadbackVerdict::Mismatch | ReadbackVerdict::Unavailable => {
                    observe(context, word);
                    crate::personal_host::revoke_feedback();
                    Attempt::TextUnverified
                }
            }
        }
    }
}

unsafe fn send_msg_result(h: HWND, id: u32, wp: usize, lp: isize) -> Option<usize> {
    let mut result = 0usize;
    let ok = SendMessageTimeoutW(
        h,
        id,
        WPARAM(wp),
        LPARAM(lp),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        NATIVE_MSG_TIMEOUT_MS,
        Some(&mut result as *mut usize),
    );
    (ok.0 != 0).then_some(result)
}
unsafe fn msg(h: HWND, id: u32, wp: usize, lp: isize) -> bool {
    send_msg_result(h, id, wp, lp).is_some()
}
unsafe fn positions(h: HWND) -> Option<(u32, u32)> {
    let mut a = u32::MAX;
    let mut b = u32::MAX;
    (msg(
        h,
        0xb0,
        &mut a as *mut u32 as usize,
        &mut b as *mut u32 as isize,
    ) && b < i32::MAX as u32)
        .then_some((a, b))
}
/// Select the exact replacement span and stop the current RichEdit typing
/// group so a single Undo reverses this replacement. Returns None without
/// sending EM_REPLACESEL if any pre-edit check fails.
unsafe fn native_preflight(c: Check, out: &str, units: u32) -> Option<(usize, usize)> {
    if out.encode_utf16().count() != units as usize {
        return None;
    }
    let h = c.input();
    let (a, end) = positions(h)?;
    let Some(start) = end.checked_sub(units) else {
        return None;
    };
    if a != end || !c.valid() {
        return None;
    }
    // Plain Edit ignores it; RichEdit separates the Undo group. Best effort.
    let _ = msg(h, EM_STOPGROUPTYPING, 0, 0);
    if !msg(h, 0xb1, start as usize, end as isize) {
        return None;
    }
    if positions(h) != Some((start, end)) || !c.valid() {
        collapse_if_selected(c, start as usize, end as usize);
        return None;
    }
    Some((start as usize, end as usize))
}
unsafe fn native_replace(c: Check, out: &str) -> bool {
    let h = c.input();
    let buf: Vec<u16> = out.encode_utf16().chain([0]).collect();
    msg(h, 0xc2, 1, buf.as_ptr() as isize)
}
/// Restore a collapsed caret only; never changes text and never retries the
/// replacement. Used after a failed pre-edit/post-edit check.
unsafe fn collapse_if_selected(c: Check, start: usize, end: usize) {
    let h = c.input();
    if positions(h) == Some((start as u32, end as u32)) {
        let _ = msg(h, 0xb1, end, end as isize);
    }
}
/// Bounded native readback: caret must be collapsed at the expected end and
/// WM_GETTEXT must contain the exact replacement at the edited span. Longer
/// documents fall back to one UIA TextPattern tail read at the caret.
/// `Aborted` means the context went stale while reading (not a wrong-write
/// observation); `Mismatch`/`Unavailable` fail closed and quarantine.
unsafe fn native_readback(
    a: &IUIAutomation,
    _p: &IUIAutomationTextPattern,
    c: Check,
    start: usize,
    end: usize,
    out: &str,
) -> ReadbackVerdict {
    let h = c.input();
    if positions(h) != Some((end as u32, end as u32)) {
        return if c.valid() {
            ReadbackVerdict::Mismatch
        } else {
            ReadbackVerdict::Aborted
        };
    }
    if let Some(len) = send_msg_result(h, WM_GETTEXTLENGTH, 0, 0) {
        if len < NATIVE_READBACK_CAP {
            let mut buf = vec![0u16; len + 1];
            if let Some(copied) =
                send_msg_result(h, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)
            {
                let n = copied.min(buf.len()).min(len);
                let matched = edit_guard::native_suffix_matches(&buf[..n], start, end, out);
                if !c.valid() {
                    return ReadbackVerdict::Aborted;
                }
                return if matched {
                    ReadbackVerdict::Confirmed
                } else {
                    ReadbackVerdict::Mismatch
                };
            }
        }
    }
    let tail = uia_tail(a, c, out.encode_utf16().count());
    let verdict = edit_guard::readback_observed(out, tail.as_deref());
    if !c.valid() {
        ReadbackVerdict::Aborted
    } else {
        verdict
    }
}
/// Bounded UIA tail read immediately before a collapsed caret. Returns None
/// for any unavailable/unsafe state so the caller retries only reads and
/// ultimately fails closed without rewriting.
unsafe fn uia_tail(a: &IUIAutomation, c: Check, expected_units: usize) -> Option<String> {
    let e = a.GetFocusedElement().ok()?;
    if focus::explicit_password(&e) != Some(false) || focus::value_readonly(&e) == Some(true) {
        return None;
    }
    let host = HWND(focus::element_host(a, &e) as _);
    if host != c.input()
        && host != c.root()
        && !IsChild(c.input(), host).as_bool()
        && !IsChild(host, c.input()).as_bool()
    {
        return None;
    }
    let p: IUIAutomationTextPattern = e.GetCurrentPattern(UIA_TextPatternId).ok()?.cast().ok()?;
    let r = selection(&p)?;
    let back = expected_units.saturating_add(16).min(MAX_READ as usize) as i32;
    let span = r.Clone().ok()?;
    let _ = span.MoveEndpointByUnit(START, CHAR, -back).ok()?;
    let s = span.GetText(MAX_READ).ok()?.to_string();
    (s.chars().count() <= MAX_READ as usize).then_some(s)
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                dwExtraInfo: LNG_INPUT,
                ..Default::default()
            },
        },
    }
}
fn batch(out: &str) -> Vec<INPUT> {
    // One serial Windows input batch, no clipboard and no destructive
    // Backspace sequence. Only mapped, single-unit BMP characters are eligible.
    let mut v = Vec::with_capacity(2 + out.len() * 4);
    v.push(key(VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0)));
    for _ in out.encode_utf16() {
        v.push(key(VK_LEFT, 0x4b, KEYEVENTF_EXTENDEDKEY));
        v.push(key(VK_LEFT, 0x4b, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP));
    }
    v.push(key(VK_SHIFT, 0, KEYEVENTF_KEYUP));
    for unit in out.encode_utf16() {
        v.push(key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE));
        v.push(key(
            VIRTUAL_KEY(0),
            unit,
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
        ));
    }
    v
}
unsafe fn replace_unicode(c: Check, out: &str) -> bool {
    let v = batch(out);
    c.valid() && SendInput(&v, std::mem::size_of::<INPUT>() as i32) == v.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate(
        text: &str,
        count: i32,
        dir: correction::Direction,
        prior: f32,
    ) -> Option<String> {
        let (context, word) = split_auto(text, count)?;
        if word.encode_utf16().count() != count as usize {
            return None;
        }
        let mut out = corrected_word(context, word, dir, prior)?;
        if out.encode_utf16().count() != count as usize {
            return None;
        }
        out.push(' ');
        Some(out)
    }
    fn manual_candidate(text: &str, dir: correction::Direction, prior: f32) -> Option<String> {
        let (context, word) = split_manual(text)?;
        corrected_word(context, word, dir, prior)
    }
    #[test]
    fn require_positive_editable_evidence() {
        assert!(edit_guard::editable(Some(false), None));
        assert!(edit_guard::editable(None, Some(false)));
        assert!(!edit_guard::editable(None, None));
        assert!(!edit_guard::editable(Some(true), Some(false)));
        assert!(!edit_guard::editable(Some(false), Some(true)));
    }
    #[test]
    fn serial_manual_bit_round_trips() {
        for serial in [0usize, 1, 42, MANUAL_BIT - 1] {
            assert_eq!(unwire_serial(wire_serial(serial, false)), (serial, false));
            assert_eq!(unwire_serial(wire_serial(serial, true)), (serial, true));
            assert_eq!(wire_serial(serial, false) & MANUAL_BIT, 0);
            assert_ne!(wire_serial(serial, true) & MANUAL_BIT, 0);
        }
    }
    #[test]
    fn modifier_classification() {
        assert_eq!(modifier_bit(0x11), MOD_CTRL);
        assert_eq!(modifier_bit(0xa3), MOD_CTRL);
        assert_eq!(modifier_bit(0x12), MOD_ALT);
        assert_eq!(modifier_bit(0xa5), MOD_ALT);
        assert_eq!(modifier_bit(0x10), MOD_SHIFT);
        assert_eq!(modifier_bit(0xa1), MOD_SHIFT);
        assert_eq!(modifier_bit(0x5b), MOD_WIN);
        assert_eq!(modifier_bit(0x13), 0); // Pause is not a modifier
        assert_eq!(modifier_bit(0x20), 0);
    }
    #[test]
    fn context_parsing_and_boundaries() {
        use correction::Direction::*;
        assert_eq!(split_auto("ghbdtn ", 6), Some(("", "ghbdtn")));
        assert_eq!(split_auto(" ghbdtn ", 6), Some((" ", "ghbdtn")));
        assert_eq!(
            split_auto("\nghbdtn\u{a0}", 6),
            Some(("\n", "ghbdtn"))
        );
        assert_eq!(
            split_auto("I know ghbdtn ", 6),
            Some(("I know ", "ghbdtn"))
        );
        assert_eq!(split_auto("ghbdtn", 6), None);
        assert_eq!(split_auto("ghbdtn  ", 6), None);
        assert_eq!(split_auto("noghbdtn ", 6), None);
        assert_eq!(split_auto("foo(ghbdtn ", 6), None);
        assert_eq!(split_manual("ghbdtn"), Some(("", "ghbdtn")));
        assert_eq!(
            split_manual("I know ghbdtn"),
            Some(("I know ", "ghbdtn"))
        );
        assert_eq!(split_manual("ghbdtn "), None);
        assert_eq!(split_manual(""), None);
        assert_eq!(split_manual(&"a".repeat(34)), None);
        assert_eq!(split_auto("z ", 1), Some(("", "z")));
        assert_eq!(
            split_auto("Я постараюсь z ", 1),
            Some(("Я постараюсь ", "z"))
        );
        assert_eq!(split_auto("Яz ", 1), None);
        assert_eq!(split_auto("x z ", 1), Some(("x ", "z")));
        let long = format!("{} z ", "Я постараюсь ".repeat(20));
        let (context, word) = split_auto(&long, 1).unwrap();
        assert_eq!(word, "z");
        assert_eq!(context.len(), long.len() - 2);
        assert_eq!(candidate(&long, 1, ToRu, 0.0).as_deref(), Some("я "));
        assert_eq!(
            manual_candidate("ghbdtn", ToRu, 0.0).as_deref(),
            Some("привет")
        );
        assert_eq!(
            manual_candidate("Я постараюсь z", ToRu, 0.0).as_deref(),
            Some("я")
        );
        assert_eq!(manual_candidate("руддщ", ToEn, 0.0).as_deref(), Some("hello"));
        assert_eq!(manual_candidate("ghbdtn ", ToRu, 0.0), None);
    }
    #[test]
    fn token_extraction_rejects_pure_punctuation_and_brackets() {
        use correction::Direction::*;
        for (text, count) in [
            ("... ", 3),
            (". ", 1),
            (", ", 1),
            ("; ", 1),
            ("[ ", 1),
            ("] ", 1),
            ("\" ", 1),
            ("' ", 1),
            ("~ ", 1),
            ("[] ", 2),
            ("123 ", 3),
            ("__ ", 2),
        ] {
            assert_eq!(split_auto(text, count), None, "{text:?}");
            assert_eq!(candidate(text, count, ToRu, 0.0), None, "{text:?}");
        }
        for text in ["...", ".", ",", ";", "[]", "\"'", "~", "123", "__"] {
            assert_eq!(split_manual(text), None, "{text:?}");
            assert_eq!(manual_candidate(text, ToRu, 0.0), None, "{text:?}");
        }
        assert!(token_has_letter("ghbdtn"));
        assert!(token_has_letter("[ghbdtn]"));
        assert!(!token_has_letter("..."));
        assert!(!token_has_letter("[]"));
        assert!(!token_has_letter("\"'"));
    }
    #[test]
    fn punctuation_key_words_extract_whole_and_correct() {
        use correction::Direction::*;
        for (text, count) in [
            ("[ghbdtn] ", 8),
            ("\"ghbdtn ", 7),
            ("ghbdtn; ", 7),
        ] {
            let (context, word) = split_auto(text, count).unwrap();
            assert_eq!(context, "");
            assert_eq!(format!("{word} "), text);
        }
        assert_eq!(split_manual("[ghbdtn]"), Some(("", "[ghbdtn]")));
        assert_eq!(split_manual("\"ghbdtn"), Some(("", "\"ghbdtn")));
        assert_eq!(split_manual("ghbdtn;"), Some(("", "ghbdtn;")));
        // Positive punctuation-key corrections remain intact.
        assert_eq!(
            candidate("cgfcb,j ", 7, ToRu, 0.0).as_deref(),
            Some("спасибо ")
        );
        assert_eq!(
            candidate("k.,k. ", 5, ToRu, 0.0).as_deref(),
            Some("люблю ")
        );
        assert_eq!(
            candidate("[jhjij ", 6, ToRu, 0.0).as_deref(),
            Some("хорошо ")
        );
        assert_eq!(
            candidate("ghbdtn, ", 7, ToRu, 0.0).as_deref(),
            Some("привет, ")
        );
        assert_eq!(
            candidate("Ghbdtn! ", 7, ToRu, 0.0).as_deref(),
            Some("Привет! ")
        );
        assert_eq!(
            manual_candidate("cgfcb,j", ToRu, 0.0).as_deref(),
            Some("спасибо")
        );
        assert_eq!(
            manual_candidate("k.,k.", ToRu, 0.0).as_deref(),
            Some("люблю")
        );
        // Unmatched punctuation-key wrappers must not turn into letters. The
        // engine rejects the unknown punctuation-key target; extraction passes
        // the full token through unchanged.
        for (text, count) in [
            ("[ghbdtn] ", 8),
            ("\"ghbdtn ", 7),
            ("ghbdtn; ", 7),
        ] {
            assert_eq!(candidate(text, count, ToRu, 0.0), None, "{text:?}");
        }
        for text in ["[ghbdtn]", "\"ghbdtn", "ghbdtn;"] {
            assert_eq!(manual_candidate(text, ToRu, 0.0), None, "{text:?}");
        }
    }
    #[test]
    fn run_idle_timeout_and_space_age() {
        assert!(run_should_reset(0, 1_000, RUN_IDLE_GAP_MS));
        assert!(!run_should_reset(1_000, 2_500, RUN_IDLE_GAP_MS));
        assert!(run_should_reset(1_000, 2_501, RUN_IDLE_GAP_MS));
        assert!(!run_should_reset(5_000, 4_000, RUN_IDLE_GAP_MS));
        assert_eq!(next_run_count(4, 1_000, 2_500), 5);
        assert_eq!(next_run_count(4, 1_000, 2_501), 1);
        assert_eq!(next_run_count(33, 1_000, 2_501), 1);
        assert_eq!(next_run_count(0, 0, 1_000), 1);
        assert!(space_run_fresh(1_000, 3_000));
        assert!(!space_run_fresh(1_000, 3_001));
        assert!(!space_run_fresh(0, 1_000));
        assert!(space_run_fresh(5_000, 4_000));
        assert!(SPACE_MAX_AGE_MS > RUN_IDLE_GAP_MS);
    }
    #[test]
    fn mouse_events_reset_the_run() {
        for msg in [
            WM_LBUTTONDOWN,
            WM_LBUTTONUP,
            WM_RBUTTONDOWN,
            WM_RBUTTONUP,
            WM_MBUTTONDOWN,
            WM_MBUTTONUP,
            WM_XBUTTONDOWN,
            WM_XBUTTONUP,
            WM_MOUSEWHEEL,
            WM_MOUSEHWHEEL,
        ] {
            assert!(mouse_resets_run(msg), "{msg:#x}");
        }
        assert!(!mouse_resets_run(WM_MOUSEMOVE));
        assert!(!mouse_resets_run(WM_KEYDOWN));
        assert!(!mouse_resets_run(0));
        LENGTH.set(7);
        LAST_KEY_MS.set(1234);
        reset_run();
        assert_eq!(LENGTH.get(), 0);
        assert_eq!(LAST_KEY_MS.get(), 0);
    }
    #[test]
    fn require_exact_run_and_boundary() {
        use correction::Direction::*;
        for t in ["ghbdtn ", " ghbdtn ", "\nghbdtn\u{a0}"] {
            assert_eq!(candidate(t, 6, ToRu, 0.0).as_deref(), Some("привет "));
        }
        assert_eq!(
            candidate("руддщ ", 5, ToEn, 0.0).as_deref(),
            Some("hello ")
        );
        assert_eq!(
            candidate("GHBDTN ", 6, ToRu, 0.0).as_deref(),
            Some("ПРИВЕТ ")
        );
        assert_eq!(
            candidate("ghbdtttn ", 8, ToRu, 0.0).as_deref(),
            Some("привееет ")
        );
        for t in [
            "xghbdtn ",
            "@ghbdtn ",
            "foo(ghbdtn ",
            "foo.ghbdtn ",
            "ghbdtn",
            "ghbdtn  ",
            "ghbdtn\n",
            "ghb tn ",
            "https ",
        ] {
            assert_eq!(candidate(t, 6, ToRu, 0.0), None, "{t:?}");
        }
        assert_eq!(candidate("ghbdtn ", 5, ToRu, 0.0), None);
        assert_eq!(candidate("ghbdtn ", 7, ToRu, 0.0), None);
    }
    #[test]
    fn short_words_use_context() {
        use correction::Direction::*;
        let ru = "Я постараюсь ";
        let en = "I just don't know what to ";
        assert_eq!(
            candidate(&format!("{ru}z "), 1, ToRu, 0.0).as_deref(),
            Some("я ")
        );
        assert_eq!(candidate(&format!("{en}z "), 1, ToRu, 0.0), None);
        assert_eq!(
            candidate("lf ", 2, ToRu, 0.0).as_deref(),
            Some("да ")
        );
        assert_eq!(
            candidate(&format!("{ru}lf "), 2, ToRu, 0.0).as_deref(),
            Some("да ")
        );
        assert_eq!(
            candidate(&format!("{ru}yt "), 2, ToRu, 0.0).as_deref(),
            Some("не ")
        );
        assert_eq!(candidate(&format!("{en}yt "), 2, ToRu, 0.0), None);
        assert_eq!(
            candidate("ytn ", 3, ToRu, 0.0).as_deref(),
            Some("нет ")
        );
        assert_eq!(
            candidate(&format!("{ru}vs "), 2, ToRu, 0.0).as_deref(),
            Some("мы ")
        );
        assert_eq!(candidate(&format!("{en}vs "), 2, ToRu, 0.0), None);
    }
    #[test]
    fn bounded_read_windows_cover_context_and_short_words() {
        for count in 1..=MAX_TOKEN as i32 {
            let back = read_back(false, count);
            assert!(back <= -3 && -back <= MAX_READ, "count={count} back={back}");
            assert_eq!(-back, count + CONTEXT_CHARS + 2);
            let min = read_min_chars(false, count);
            assert_eq!(min, count as usize + 2);
            assert!(min <= MAX_READ as usize);
        }
        assert_eq!(read_back(true, 0), -(CONTEXT_CHARS + MAX_TOKEN as i32 + 2));
        assert_eq!(read_min_chars(true, 0), 2);
        assert_eq!(read_back(false, 1), -(CONTEXT_CHARS + 3));
        assert!(MAX_TOKEN as i32 + CONTEXT_CHARS + 2 <= MAX_READ);
    }
    #[test]
    fn doc_start_and_winforms_clamp_boundaries() {
        // Automatic word + trailing space at document start is valid.
        assert!(bounded_read_ok(7, true, false, 6));
        // The same width away from document start means the provider clamped
        // away the preceding text/boundary character.
        assert!(!bounded_read_ok(7, false, false, 6));
        assert!(bounded_read_ok(8, false, false, 6));
        // Short words: 1..=3 chars still require a preceding character unless
        // the read really starts at the document start.
        assert!(bounded_read_ok(2, true, false, 1));
        assert!(!bounded_read_ok(2, false, false, 1));
        assert!(bounded_read_ok(3, false, false, 1));
        assert!(bounded_read_ok(4, true, false, 3));
        assert!(!bounded_read_ok(4, false, false, 3));
        assert!(bounded_read_ok(5, false, false, 3));
        // Manual reads have no trailing space and need a preceding character
        // only when not at document start.
        assert!(bounded_read_ok(1, true, true, 0));
        assert!(!bounded_read_ok(1, false, true, 0));
        assert!(bounded_read_ok(2, false, true, 0));
    }
    #[test]
    fn corrected_word_without_active_personal_bias_matches_legacy() {
        use correction::Direction::*;
        for (ctx, word, dir, prior) in [
            ("Я хочу сказать ", "ghbdtn", ToRu, 0.0),
            ("", "deps", ToRu, 0.0),
            ("Я хочу сказать ", "ye", ToRu, 0.0),
            ("I want ", "руддщ", ToEn, 0.0),
            ("const ", "ghbdtn", ToRu, 0.0),
        ] {
            assert_eq!(
                corrected_word(ctx, word, dir, prior),
                correction::correction_context(word, dir, ctx, prior),
                "{word:?} {ctx:?}"
            );
        }
        // Width preservation still filters any replacement.
        assert_eq!(corrected_word("Я хочу сказать ", "ghbdtn", ToRu, 0.0).as_deref(), Some("привет"));
        assert_eq!(corrected_word("", "deps", ToRu, 0.0), None);
    }

    #[test]
    fn output_utf16_length_equals_count() {
        use correction::Direction::*;
        for (text, count, dir, want) in [
            ("ghbdtn ", 6, ToRu, "привет "),
            ("GHBDTN ", 6, ToRu, "ПРИВЕТ "),
            ("ghbdtttn ", 8, ToRu, "привееет "),
            ("руддщ ", 5, ToEn, "hello "),
            ("Cgfcb,j! ", 8, ToRu, "Спасибо! "),
        ] {
            let out = candidate(text, count, dir, 0.0).expect(text);
            assert_eq!(out, want);
            assert_eq!(out.encode_utf16().count(), count as usize + 1);
        }
    }
    #[test]
    fn unicode_batch_uses_exact_width() {
        let v = batch("привет ");
        assert_eq!(v.len(), 30);
        unsafe {
            assert_eq!(v[15].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            assert_eq!(v[16].Anonymous.ki.wScan, 'п' as u16);
            assert_eq!(v[29].Anonymous.ki.wScan, 32);
        }
    }
    #[test]
    fn verified_cue_direction_matches_layout_pair() {
        use correction::Direction::*;
        assert_eq!(cue_kind(ToRu), CueKind::EnToRu);
        assert_eq!(cue_kind(ToRu).text(), "EN → RU");
        assert_eq!(cue_kind(ToEn), CueKind::RuToEn);
        assert_eq!(cue_kind(ToEn).text(), "RU → EN");
    }
}
