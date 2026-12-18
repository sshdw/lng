//! Cross-app replacement is opt-in. The callback does not translate keys or
//! store characters. It only counts a typing run and schedules a space check.
//! Pause/Break queues a manual check for the word immediately before the caret.
//! Only the UI Automation worker can inspect an actual word and its bounded
//! context, after verifying the editor. Requests are invalidated by further
//! typing or focus changes.
use crate::{correction, focus_track as focus, glass};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End as END, TextPatternRangeEndpoint_Start as START,
    TextUnit_Character as CHAR, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_IsReadOnlyAttributeId, UIA_TextPatternId,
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
/// Total retry sleep is 40 ms (4 + 12 + 24), leaving the UIA worker free to
/// handle newer classification jobs well before the 80 ms pill hide timer.
/// Retries run only when UIA state was incomplete (`attempt` returned `None`).
const RETRY_MS: [u64; 3] = [4, 12, 24];
/// Native Edit/RichEdit messages normally complete immediately; cap each
/// synchronous message so an unresponsive host cannot stall the UIA worker.
const NATIVE_MSG_TIMEOUT_MS: u32 = 30;
const MOD_CTRL: u8 = 1;
const MOD_ALT: u8 = 2;
const MOD_SHIFT: u8 = 4;
const MOD_WIN: u8 = 8;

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
thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static LENGTH: Cell<u8> = const { Cell::new(0) };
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

pub fn cancel() {
    LENGTH.set(0);
    bump_serial();
}
pub fn enable(on: bool) {
    cancel();
    LENGTH.set(0);
    MODS.set(0);
    if !on {
        if let Ok(mut g) = SESSION.lock() {
            *g = None;
        }
    }
    unsafe {
        if let Some(h) = HOOK.take() {
            let _ = UnhookWindowsHookEx(h);
        }
        if on {
            let inst = GetModuleHandleW(PCWSTR::null())
                .ok()
                .map(|v| HINSTANCE(v.0));
            HOOK.set(SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), inst, 0).ok());
        }
    }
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
        let serial = bump_serial();
        // Every keydown consumes the count, so only the arms below preserve or
        // update it. Arrows, Enter/Tab/Esc/Delete, IME keys and modifier
        // combos leave the run reset to zero and cannot fire on a later Space.
        let count = LENGTH.take();
        match vk {
            0x20 => {
                // Space: check words of 1..=33 typed characters.
                if !combo && (1..=MAX_TOKEN as u8).contains(&count) {
                    queue(serial, count as i32, false);
                }
            }
            0x13 => {
                // VK_PAUSE: opt-in manual check; no modifiers may be held.
                if mods == 0 {
                    queue(serial, 0, true);
                }
            }
            0x41..=0x5a | 0x30..=0x39 | 0xba..=0xc0 | 0xdb..=0xde => {
                if !combo {
                    LENGTH.set(count.saturating_add(1));
                }
            }
            0x10 | 0xa0 | 0xa1 => {
                // Shift preserves the run count.
                if !combo {
                    LENGTH.set(count);
                }
            }
            8 => {
                if !combo {
                    LENGTH.set(count.saturating_sub(1));
                }
            }
            _ => {}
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
    fn valid(self) -> bool {
        unsafe {
            SERIAL.load(Acquire) == self.serial
                && self.at.elapsed() < MAX_AGE
                && GetForegroundWindow() == self.root()
                && focus::foreground_input(self.root()) == Some(self.input())
                && GetKeyboardLayout(GetWindowThreadProcessId(self.input(), None)).0 as usize
                    == self.layout
                && ![
                    VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON,
                ]
                .iter()
                .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
        }
    }
}

fn class(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { RealGetWindowClassW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase()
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

fn corrected_word(
    context_before: &str,
    word: &str,
    dir: correction::Direction,
    prior: f32,
) -> Option<String> {
    let width = word.encode_utf16().count();
    let out = correction::correction_context(word, dir, context_before, prior)?;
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
    if word.chars().any(char::is_whitespace) {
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
    if !(1..=MAX_TOKEN).contains(&n) || word.encode_utf16().count() > MAX_TOKEN {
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
    let cls = class(c.input());
    if cls.is_empty()
        || matches!(
            cls.as_str(),
            "scintilla" | "consolewindowclass" | "cascadia_hosting_window_class"
        )
        || class(c.root()) == "lngpractice"
    {
        return;
    }
    let native = cls == "edit" || cls.starts_with("richedit");
    if native
        && unsafe { GetWindowLongPtrW(c.input(), GWL_STYLE) }
            & ((ES_READONLY | ES_PASSWORD) as isize)
            != 0
    {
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
        if let Some(edited) = unsafe { attempt(auto, c, dir, native) } {
            if edited && c.valid() {
                unsafe {
                    let _ = PostMessageW(
                        Some(c.root()),
                        WM_INPUTLANGCHANGEREQUEST,
                        WPARAM(0),
                        LPARAM(target.0 as isize),
                    );
                }
            }
            break;
        }
    }
}
unsafe fn attempt(
    a: &IUIAutomation,
    c: Check,
    dir: correction::Direction,
    native: bool,
) -> Option<bool> {
    unsafe {
        let e = a.GetFocusedElement().ok()?;
        let kind = e.CurrentControlType().ok()?;
        if !(kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId)
            || focus::explicit_password(&e) != Some(false)
            || !e.CurrentIsEnabled().ok()?.as_bool()
            || !e.CurrentHasKeyboardFocus().ok()?.as_bool()
        {
            return Some(false);
        }
        let host = HWND(focus::element_host(a, &e) as _);
        if host != c.input()
            && host != c.root()
            && !IsChild(c.input(), host).as_bool()
            && !IsChild(host, c.input()).as_bool()
        {
            return Some(false);
        }
        let p: IUIAutomationTextPattern = e.GetCurrentPattern(UIA_TextPatternId).ok()?.cast().ok()?;
        let r = selection(&p)?;
        let control_ro = focus::value_readonly(&e);
        let range_ro = r
            .GetAttributeValue(UIA_IsReadOnlyAttributeId)
            .ok()
            .and_then(|v| focus::explicit_bool(&v));
        if !editable(control_ro, range_ro) || !c.valid() {
            return Some(false);
        }
        let (text, at_doc_start) = read_at(&p, &r, c)?;
        let parsed = if c.manual {
            split_manual(&text)
        } else {
            if !text.ends_with([' ', '\u{a0}']) {
                return None;
            }
            split_auto(&text, c.count)
        };
        let Some((context, word)) = parsed else {
            return Some(false);
        };
        if context.is_empty() && !at_doc_start {
            return Some(false);
        }
        let word_width = word.encode_utf16().count();
        if word_width == 0
            || word_width > MAX_TOKEN
            || (!c.manual && word_width != c.count as usize)
        {
            return Some(false);
        }
        let prior = session_prior();
        let corrected = corrected_word(context, word, dir, prior);
        let Some(corrected) = corrected else {
            observe(context, word);
            return Some(false);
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
            return Some(false);
        }
        let mut out = corrected.clone();
        let units = if c.manual {
            word_width
        } else {
            out.push(' ');
            word_width + 1
        } as u32;
        let edited = if native && host == c.input() {
            replace_edit(c, &out, units)
        } else {
            replace_unicode(c, &out)
        };
        observe(context, if edited { &corrected } else { word });
        Some(edited)
    }
}

fn editable(control: Option<bool>, range: Option<bool>) -> bool {
    !matches!(
        (control, range),
        (Some(true), _) | (_, Some(true)) | (None, None)
    )
}

unsafe fn msg(h: HWND, id: u32, wp: usize, lp: isize) -> bool {
    SendMessageTimeoutW(
        h,
        id,
        WPARAM(wp),
        LPARAM(lp),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        NATIVE_MSG_TIMEOUT_MS,
        None,
    )
    .0 != 0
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
unsafe fn replace_edit(c: Check, out: &str, units: u32) -> bool {
    if out.encode_utf16().count() != units as usize {
        return false;
    }
    let h = c.input();
    let Some((a, end)) = positions(h) else {
        return false;
    };
    let Some(start) = end.checked_sub(units) else {
        return false;
    };
    let buf: Vec<u16> = out.encode_utf16().chain([0]).collect();
    if a != end || !c.valid() || !msg(h, 0xb1, start as usize, end as isize) {
        return false;
    }
    if positions(h) != Some((start, end)) {
        return false;
    }
    if !c.valid() || !msg(h, 0xc2, 1, buf.as_ptr() as isize) {
        if positions(h) == Some((start, end)) {
            msg(h, 0xb1, end as usize, end as isize);
        }
        return false;
    }
    positions(h) == Some((end, end))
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
        assert!(editable(Some(false), None));
        assert!(editable(None, Some(false)));
        assert!(!editable(None, None));
        assert!(!editable(Some(true), Some(false)));
        assert!(!editable(Some(false), Some(true)));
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
}
