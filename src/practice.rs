//! Opt-in scratch editor. Running this process separately lets the normal
//! accessibility pipeline see a real native edit with the same focus rules.
use crate::correction::{self, Run};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyboardLayout, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
const EDIT_ID: i32 = 71;
const EM_GETSEL: u32 = 0xb0;
const EM_SETSEL: u32 = 0xb1;
const EM_REPLACESEL: u32 = 0xc2;
const EM_GETTEXTRANGE: u32 = WM_USER + 75;
const EM_STOPGROUPTYPING: u32 = WM_USER + 88;

fn send(h: HWND, id: u32, wp: usize, lp: isize) -> isize {
    unsafe { SendMessageW(h, id, Some(WPARAM(wp)), Some(LPARAM(lp))).0 }
}
fn caret(h: HWND) -> Option<usize> {
    let mut a = 0u32;
    let mut b = 0u32;
    send(
        h,
        EM_GETSEL,
        (&mut a as *mut u32) as usize,
        (&mut b as *mut u32) as isize,
    );
    (a == b && a <= i32::MAX as u32).then_some(a as usize)
}
#[repr(C)]
struct Range {
    from: i32,
    to: i32,
    buf: *mut u16,
}
fn suffix(h: HWND, from: usize, to: usize) -> Option<String> {
    if to <= from || to - from > 36 || to > i32::MAX as usize {
        return None;
    }
    let mut buf = [0u16; 37];
    let mut range = Range {
        from: from as i32,
        to: to as i32,
        buf: buf.as_mut_ptr(),
    };
    let n = send(h, EM_GETTEXTRANGE, 0, (&mut range as *mut Range) as isize);
    if n != (to - from) as isize {
        return None;
    }
    String::from_utf16(&buf[..n as usize]).ok()
}
fn boundary(h: HWND, start: usize, end: usize) -> Option<String> {
    if start > 0
        && !suffix(h, start - 1, start)?
            .chars()
            .all(char::is_whitespace)
    {
        return None;
    }
    if let Some(next) = suffix(h, end, end + 1) {
        if !next.chars().all(char::is_whitespace) {
            return None;
        }
    }
    let s = suffix(h, start, end)?;
    s.strip_suffix(' ').map(str::to_owned)
}
// This HWND is our own plain, unmasked RichEdit. All range operations
// execute synchronously on its owner thread, outside window callbacks.
fn input(root: HWND, h: HWND, msg: &MSG, run: &mut Run, enabled: bool) {
    let dir = unsafe { GetKeyboardLayout(0) };
    let active = || unsafe {
        GetForegroundWindow() == root && GetFocus() == h && GetKeyboardLayout(0) == dir
    };
    let ch = char::from_u32(msg.wParam.0 as u32);
    let before = if enabled && msg.hwnd == h && msg.message == WM_CHAR && active() {
        caret(h)
    } else {
        None
    };
    unsafe {
        let _ = TranslateMessage(msg);
        DispatchMessageW(msg);
    }
    if matches!(
        msg.message,
        WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_PASTE
            | WM_UNDO
            | WM_CUT
            | WM_IME_STARTCOMPOSITION
            | WM_INPUTLANGCHANGE
            | WM_KILLFOCUS
    ) || (msg.message == WM_KEYDOWN
        && matches!(msg.wParam.0, 8 | 9 | 13 | 17 | 18 | 33..=40 | 45 | 46))
    {
        run.reset()
    }
    if msg.message != WM_CHAR {
        return;
    }
    let (Some(before), Some(ch), Some(after)) = (before, ch, caret(h)) else {
        run.reset();
        return;
    };
    if !active() || after != before + 1 || ch.is_control() {
        run.reset();
        return;
    }
    let Some(start) = run.typed(before, after, dir.0 as usize, ch) else {
        return;
    };
    let Some((d, destination)) = correction::pair(dir) else {
        return;
    };
    let Some(token) = boundary(h, start, after) else {
        return;
    };
    let Some(mut fixed) = correction::correction(&token, d) else {
        return;
    };
    fixed.push(' ');
    let mut out = [0u16; 36];
    for (t, c) in out.iter_mut().zip(fixed.encode_utf16()) {
        *t = c
    }
    if !active() || caret(h) != Some(after) || boundary(h, start, after).as_deref() != Some(&token)
    {
        return;
    }
    send(h, EM_STOPGROUPTYPING, 0, 0);
    send(h, EM_SETSEL, start, after as isize);
    send(h, EM_REPLACESEL, 1, out.as_ptr() as isize);
    send(h, EM_STOPGROUPTYPING, 0, 0);
    if active() && caret(h) == Some(after) && suffix(h, start, after).as_deref() == Some(&fixed) {
        unsafe {
            let _ = PostMessageW(
                Some(root),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(destination.0 as isize),
            );
        }
    }
}
unsafe extern "system" fn parent(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE | WM_SETFOCUS => {
                if let Ok(edit) = GetDlgItem(Some(hwnd), EDIT_ID) {
                    if msg == WM_SETFOCUS {
                        let _ = SetFocus(Some(edit));
                    } else {
                        let mut r = RECT::default();
                        let _ = GetClientRect(hwnd, &mut r);
                        let _ = MoveWindow(edit, 0, 0, r.right, r.bottom, true);
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
pub fn open() -> windows::core::Result<()> {
    unsafe {
        let _rich = LoadLibraryW(w!("Msftedit.dll"))?;
        let inst = HINSTANCE(GetModuleHandleW(PCWSTR::null())?.0);
        let name = w!("LngPractice");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(parent),
            lpszClassName: name,
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let root = CreateWindowExW(
            Default::default(),
            name,
            w!("LNG   ·   Typing test   ·   Text is discarded on close"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            660,
            350,
            None,
            None,
            Some(inst),
            None,
        )?;
        let edit = CreateWindowExW(
            Default::default(),
            w!("RICHEDIT50W"),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WS_TABSTOP
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            0,
            0,
            630,
            300,
            Some(root),
            Some(HMENU(EDIT_ID as usize as *mut _)),
            Some(inst),
            None,
        )?;
        send(edit, WM_USER + 89, 1, 0); // EM_SETTEXTMODE, TM_PLAINTEXT
        send(
            edit,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT).0 as usize,
            1,
        );
        send(edit, 0xd3, 3, (20 << 16) | 20); // EM_SETMARGINS
        let _ = ShowWindow(root, SW_SHOWNORMAL);
        let _ = SetFocus(Some(edit));
        let mut run = Run::default();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let enabled = msg.message == WM_CHAR
                && crate::glass::preference(crate::glass::AUTO) == 1
                && FindWindowW(w!("LngTray"), PCWSTR::null()).is_ok();
            input(root, edit, &msg, &mut run, enabled);
        }
        Ok(())
    }
}
