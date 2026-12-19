//! Optional Notepad++ x64 extension. The editor calls us on its own UI thread.
//! Operates only on the active, editable, UTF-8 Normal Text document.
//! ABI reference: Notepad++ PluginInterface.h and Scintilla.h (x64).
#![allow(non_snake_case)]
use std::cell::{Cell, RefCell};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyboardLayout};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, PostMessageW, SendMessageW, WM_INPUTLANGCHANGEREQUEST,
    WM_USER,
};
#[path = "../src/correction.rs"]
mod correction;

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct Host {
    root: HWND,
    first: HWND,
    second: HWND,
}
#[repr(C)]
pub struct Command {
    name: [u16; 64],
    call: extern "C" fn(),
    id: i32,
    checked: bool,
    shortcut: usize,
}
#[repr(C)]
pub struct Notice {
    hwnd: HWND,
    id: usize,
    code: u32,
    pos: isize,
    ch: i32,
    mods: i32,
    change: i32,
    text: usize,
    len: isize,
    lines: isize,
    msg: i32,
    w: usize,
    l: isize,
    line: isize,
    fold: i32,
    last: i32,
    margin: i32,
    list: i32,
    x: i32,
    y: i32,
    token: i32,
    annotations: isize,
    updated: i32,
    method: i32,
    source: i32,
}
const fn label() -> [u16; 64] {
    let bytes = b"About LNG auto-correction";
    let mut name = [0u16; 64];
    let mut i = 0;
    while i < bytes.len() {
        name[i] = bytes[i] as u16;
        i += 1
    }
    name
}
static mut MENU: Command = Command {
    name: label(),
    call: about,
    id: 0,
    checked: false,
    shortcut: 0,
};
extern "C" fn about() {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
    unsafe {
        let _=MessageBoxW(None,w!("Use the LNG tray menu to enable Auto-correct EN ↔ RU. Type in a UTF-8 Normal Text tab and press Space. Ctrl+Z undoes a correction."),w!("LNG"),MB_OK);
    }
}
thread_local! {
    static HOST:Cell<Host>=Cell::default();
    static RUN:RefCell<correction::Run>=RefCell::default();
    static SESSION:RefCell<correction::Session>=RefCell::default();
    static LAST:Cell<(usize,isize)>=Cell::default();
    static BUSY:Cell<bool>=const{Cell::new(false)};
}
#[no_mangle]
pub extern "C" fn isUnicode() -> i32 {
    1
}
#[no_mangle]
pub extern "C" fn setInfo(host: Host) {
    HOST.set(host)
}
#[no_mangle]
pub extern "C" fn getName() -> *const u16 {
    w!("LNG").as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn getFuncsArray(n: *mut i32) -> *mut Command {
    if !n.is_null() {
        unsafe { *n = 1 }
    }
    std::ptr::addr_of_mut!(MENU)
}
#[no_mangle]
pub extern "C" fn messageProc(_: u32, _: usize, _: isize) -> isize {
    1
}

fn reset() {
    RUN.with_borrow_mut(|r| r.reset());
}
const CONTEXT_BYTES: usize = 240;
// 33 mapped BMP characters, at most 2 UTF-8 bytes each (Cyrillic).
const MAX_TOKEN_BYTES: usize = 66;
fn trim_utf8_start(buf: &[u8]) -> &[u8] {
    let mut first = 0;
    while first < buf.len() && (buf[first] & 0xc0) == 0x80 {
        first += 1;
    }
    &buf[first..]
}
fn token_from_bytes(bytes: &[u8]) -> Option<&str> {
    let token = std::str::from_utf8(bytes).ok()?;
    token.chars().any(char::is_alphabetic).then_some(token)
}
fn context_before(byte: &impl Fn(usize) -> u8, start: usize) -> String {
    let from = start.saturating_sub(CONTEXT_BYTES);
    if from == start {
        return String::new();
    }
    let mut buf = Vec::with_capacity(start - from);
    for i in from..start {
        buf.push(byte(i));
    }
    std::str::from_utf8(trim_utf8_start(&buf))
        .map(str::to_owned)
        .unwrap_or_default()
}
fn enabled() -> bool {
    let mut flag = 0u32;
    let mut n = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\LngPill"),
            w!("AutoCorrect"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut flag as *mut u32).cast()),
            Some(&mut n),
        )
        .is_ok()
            && flag == 1
            && FindWindowW(w!("LngTray"), PCWSTR::null()).is_ok()
    }
}
#[no_mangle]
pub unsafe extern "C" fn beNotified(raw: *const Notice) {
    if raw.is_null() || BUSY.get() {
        return;
    }
    let notice = unsafe { &*raw };
    match notice.code {
        2007 if notice.updated & 15 != 0 => {
            use windows::Win32::UI::WindowsAndMessaging::{
                EVENT_OBJECT_LOCATIONCHANGE, OBJID_CARET,
            };
            let h = HOST.get();
            if (notice.hwnd == h.first || notice.hwnd == h.second)
                && unsafe { GetFocus() == notice.hwnd && GetForegroundWindow() == h.root }
            {
                unsafe {
                    windows::Win32::UI::Accessibility::NotifyWinEvent(
                        EVENT_OBJECT_LOCATIONCHANGE,
                        notice.hwnd,
                        OBJID_CARET.0,
                        0,
                    );
                }
            }
            return;
        }
        2001 => {} // SCN_CHARADDED
        2028 | 2029 | 1010 | 1009 => {
            reset();
            return;
        }
        2008 if notice.change & (2 | 32 | 64) != 0 => {
            reset();
            return;
        }
        _ => return,
    }
    if notice.source != 0 || !enabled() {
        reset();
        return;
    }
    let h = HOST.get();
    let win = notice.hwnd;
    if win.is_invalid() || (win != h.first && win != h.second) {
        reset();
        return;
    }
    BUSY.set(true);
    correct(h, win, notice.ch);
    BUSY.set(false);
}
fn correct(h: Host, win: HWND, ch: i32) {
    let send = |to, msg, w, l| unsafe { SendMessageW(to, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 };
    let sci = |msg, w, l| send(win, msg, w, l);
    let get = |msg| sci(msg, 0, 0);
    let focused = || unsafe { GetForegroundWindow() == h.root && GetFocus() == win };
    let mut lang = -1i32;
    if !focused()
        || send(h.root, WM_USER + 1005, 0, (&mut lang as *mut i32) as isize) == 0
        || lang != 0
        || get(2137) != 65001
        || get(2140) != 0
        || get(2570) != 1
        || get(2650) != 1
        || get(2019) != 1
    {
        reset();
        return;
    }
    let doc = get(2357);
    let key = (win.0 as usize, doc);
    if LAST.replace(key) != key {
        reset();
        SESSION.with_borrow_mut(|s| *s = correction::Session::default());
    }
    let layout = unsafe { GetKeyboardLayout(0) };
    let pos = get(2008);
    let Some(c) = char::from_u32(ch as u32) else {
        reset();
        return;
    };
    if pos < c.len_utf8() as isize {
        reset();
        return;
    }
    let start = RUN.with_borrow_mut(|r| {
        r.typed(
            pos as usize - c.len_utf8(),
            pos as usize,
            layout.0 as usize,
            c,
        )
    });
    let Some(start) = start else { return };
    let Some((direction, target)) = correction::pair(layout) else {
        return;
    };
    let end = pos as usize;
    if start >= end || end - start > MAX_TOKEN_BYTES + 1 || get(2009) != pos {
        return;
    }
    let byte = |i| sci(2007, i, 0) as u8;
    if start > 0 && !byte(start - 1).is_ascii_whitespace() {
        return;
    }
    if get(2006) > pos && !byte(end).is_ascii_whitespace() {
        return;
    }
    if byte(end - 1) != b' ' {
        return;
    }
    let mut text = [0u8; MAX_TOKEN_BYTES];
    let slice = &mut text[..end - start - 1];
    for (i, b) in slice.iter_mut().enumerate() {
        *b = byte(start + i)
    }
    let Some(token) = token_from_bytes(slice) else {
        return;
    };
    let ctx = context_before(&byte, start);
    let prior = SESSION.with_borrow(|s| s.prior());
    let corrected = correction::correction_context(token, direction, &ctx, prior);
    let Some(corrected) = corrected else {
        return;
    };
    if corrected.chars().count() != token.chars().count() {
        return;
    }
    let mut fixed = corrected.clone();
    fixed.push(' ');
    if !focused()
        || !enabled()
        || get(2357) != doc
        || get(2008) != pos
        || get(2009) != pos
        || unsafe { GetKeyboardLayout(0) } != layout
        || !slice.iter().enumerate().all(|(i, &b)| b == byte(start + i))
        || byte(end - 1) != b' '
    {
        return;
    }
    let old = (get(2191), get(2193));
    get(2078); // SCI_BEGINUNDOACTION
    sci(2686, start, pos);
    let changed = sci(2194, fixed.len(), fixed.as_ptr() as isize) == fixed.len() as isize;
    if changed {
        sci(2025, start + fixed.len(), 0);
    }
    sci(2686, old.0.max(0) as usize, old.1);
    get(2079);
    if changed && focused() && get(2357) == doc && unsafe { GetKeyboardLayout(0) } == layout {
        // Update the numeric session prior only after the replacement has
        // actually been applied and verified; declined/failed attempts do not
        // bias it, and the observed token is the resulting word (no space).
        SESSION.with_borrow_mut(|s| s.observe(&ctx, &corrected));
        unsafe {
            let _ = PostMessageW(
                Some(h.root),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(target.0 as isize),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_utf8_start_skips_partial_lead_sequences() {
        assert_eq!(trim_utf8_start(b""), b"");
        assert_eq!(trim_utf8_start(b"abc"), b"abc");
        assert_eq!(trim_utf8_start(&[0x80, 0x9f, b'a']), b"a");
        assert_eq!(trim_utf8_start(&[0x80, 0x80, 0x80]), b"");
    }

    #[test]
    fn context_before_is_bounded_and_utf8_safe() {
        let prefix = "Привет, мир! ";
        let text = format!("{prefix}ghbdtn");
        let start = prefix.len();
        let text_bytes = |i: usize| text.as_bytes()[i];
        assert_eq!(context_before(&text_bytes, start), prefix);

        // Make the 240-byte context window begin inside a 4-byte character.
        let body = format!("{}ghbdtn", "a😀bяz".repeat(40));
        let start = body.len() - "ghbdtn".len();
        let from = start.saturating_sub(CONTEXT_BYTES);
        assert_eq!(body.as_bytes()[from] & 0xc0, 0x80);
        let body_bytes = |i: usize| body.as_bytes()[i];
        let expected = {
            let mut first = from;
            while first < start && (body.as_bytes()[first] & 0xc0) == 0x80 {
                first += 1;
            }
            body[first..start].to_owned()
        };
        let ctx = context_before(&body_bytes, start);
        assert_eq!(ctx, expected);
        assert!(ctx.ends_with('z'));
        assert!(ctx.chars().all(|c| !c.is_control()));

        // Invalid UTF-8 returns an empty context instead of panicking.
        let bad_lead = |_| 0xff;
        assert_eq!(context_before(&bad_lead, 1), "");
        let bad_after_continuation = |i: usize| if i == 0 { 0x80 } else { 0xf0 };
        assert_eq!(context_before(&bad_after_continuation, 2), "");
    }

    #[test]
    fn token_buffer_covers_maximum_bmp_word() {
        assert_eq!(MAX_TOKEN_BYTES, 33 * 2);
        assert!(32 * 2 + 1 <= MAX_TOKEN_BYTES + 1);
        assert_eq!(33 * 2 + 1, MAX_TOKEN_BYTES + 1);
    }

    #[test]
    fn token_extraction_rejects_pure_punctuation_and_quotes() {
        let bad: [&[u8]; 10] = [
            b"...", b".", b",", b";", b"[]", b"\"'", b"~", b"123", b"__", b"\xff",
        ];
        for input in bad {
            assert_eq!(token_from_bytes(input), None, "{input:?}");
        }
        assert_eq!(token_from_bytes(b"[ghbdtn]"), Some("[ghbdtn]"));
        assert_eq!(token_from_bytes(b"\"ghbdtn"), Some("\"ghbdtn"));
        assert_eq!(token_from_bytes(b"ghbdtn;"), Some("ghbdtn;"));
        assert_eq!(token_from_bytes(b"cgfcb,j"), Some("cgfcb,j"));
        assert_eq!(token_from_bytes(b"k.,k."), Some("k.,k."));
        assert_eq!(token_from_bytes(b"[jhjij"), Some("[jhjij"));
        assert_eq!(token_from_bytes(b"ghbdtn"), Some("ghbdtn"));
    }
}
