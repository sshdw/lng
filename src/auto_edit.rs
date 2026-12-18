//! Cross-app replacement is opt-in. The callback does not translate keys or
//! store characters. It only counts a typing run and schedules a space check.
//! Only the UI Automation worker can inspect an actual word, after verifying
//! the editor. Requests are invalidated by further typing or focus changes.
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

#[derive(Clone, Copy)]
struct Check {
    serial: usize,
    root: usize,
    input: usize,
    layout: usize,
    count: i32,
    at: Instant,
}
static SERIAL: AtomicUsize = AtomicUsize::new(0);
const LNG_INPUT: usize = 0x4c4e4738;
static PENDING: Mutex<Option<Check>> = Mutex::new(None);
thread_local! {
    static HOOK:Cell<Option<HHOOK>>=const {Cell::new(None)};
    static LENGTH:Cell<u8>=const {Cell::new(0)};
}

pub fn cancel() {
    LENGTH.set(0);
    SERIAL.fetch_add(1, AcqRel);
}
pub fn enable(on: bool) {
    cancel();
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
    if code == 0 && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let event = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if event.dwExtraInfo == LNG_INPUT && event.flags.contains(LLKHF_INJECTED) {
            return CallNextHookEx(None, code, wp, lp);
        }
        let vk = event.vkCode;
        let serial = SERIAL.fetch_add(1, AcqRel).wrapping_add(1);
        let count = LENGTH.take();
        match vk {
            0x20 if (4..=33).contains(&count) => queue(serial, count as i32),
            0x41..=0x5a | 0x30..=0x39 | 0xba..=0xc0 | 0xdb..=0xde => {
                LENGTH.set(count.saturating_add(1))
            }
            0x10 | 0xa0 | 0xa1 => LENGTH.set(count), // shift
            8 => LENGTH.set(count.saturating_sub(1)),
            _ => {}
        }
    }
    CallNextHookEx(None, code, wp, lp)
}
fn queue(serial: usize, count: i32) {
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
                root: root.0 as usize,
                input: input.0 as usize,
                layout,
                count,
                at: Instant::now(),
            });
            focus::post_correction(serial);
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
                && self.at.elapsed() < Duration::from_millis(180)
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

fn candidate(text: &str, count: i32, dir: correction::Direction) -> Option<String> {
    // Blink sometimes represents a trailing space as a nonbreaking space.
    let word = text.strip_suffix([' ', '\u{a0}'])?;
    let n = word.chars().count() as i32;
    let word = if n == count + 1 {
        word.strip_prefix(char::is_whitespace)?
    } else if n == count {
        word
    } else {
        return None;
    };
    let mut out = correction::correction(word, dir)?;
    if out.encode_utf16().count() != count as usize {
        return None;
    }
    out.push(' ');
    Some(out)
}

fn read_at(p: &IUIAutomationTextPattern, r: &IUIAutomationTextRange, n: i32) -> Option<String> {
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
        // WinForms can report the requested movement even when the endpoint
        // clamped to offset zero. Validate the actual range, not that count.
        span.MoveEndpointByUnit(START, CHAR, -(n + 2)).ok()?;
        let s = span.GetText(n + 3).ok()?.to_string();
        let width = s.chars().count() as i32;
        if width == n + 1
            && span
                .CompareEndpoints(START, &p.DocumentRange().ok()?, START)
                .ok()?
                != 0
        {
            return None;
        }
        (width == n + 1 || width == n + 2).then_some(s)
    }
}
pub fn apply(auto: &IUIAutomation, serial: usize) {
    let check = PENDING.lock().ok().and_then(|mut p| {
        if p.as_ref()?.serial == serial {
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
    // The hook runs before the host sees Space. Give the application a turn
    // and retry once if the accessibility tree has not caught up yet.
    for delay in [10, 32] {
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
    let text = read_at(&p, &r, c.count)?;
    if !text.ends_with([' ', '\u{a0}']) {
        return None;
    }
    let Some(out) = candidate(&text, c.count, dir) else {
        return Some(false);
    };
    let now = selection(&p)?;
    if !r.Compare(&now).ok()?.as_bool()
        || read_at(&p, &now, c.count)? != text
        || !matching(a, &e)
        || focus::explicit_password(&e) != Some(false)
        || !c.valid()
    {
        return Some(false);
    }
    Some(if native && host == c.input() {
        replace_edit(c, &out)
    } else {
        replace_unicode(c, &out)
    })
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
        65,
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
unsafe fn replace_edit(c: Check, out: &str) -> bool {
    let h = c.input();
    let Some((a, end)) = positions(h) else {
        return false;
    };
    let Some(start) = end.checked_sub(c.count as u32 + 1) else {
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
    #[test]
    fn require_positive_editable_evidence() {
        assert!(editable(Some(false), None));
        assert!(editable(None, Some(false)));
        assert!(!editable(None, None));
        assert!(!editable(Some(true), Some(false)));
        assert!(!editable(Some(false), Some(true)));
    }
    #[test]
    fn require_exact_run_and_boundary() {
        use correction::Direction::*;
        for t in ["ghbdtn ", " ghbdtn ", "\nghbdtn\u{a0}"] {
            assert_eq!(candidate(t, 6, ToRu).as_deref(), Some("привет "));
        }
        assert_eq!(candidate("руддщ ", 5, ToEn).as_deref(), Some("hello "));
        for t in [
            "xghbdtn ", "@ghbdtn ", "ghbdtn", "ghbdtn  ", "ghbdtn\n", "ghb tn ", "https ",
        ] {
            assert_eq!(candidate(t, 6, ToRu), None);
        }
        assert_eq!(candidate("ghbdtn ", 5, ToRu), None);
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
