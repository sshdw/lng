//! Tray icon, menu, and run-at-startup.

#![allow(dead_code)]

use std::ffi::c_void;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE, HINSTANCE, HWND,
    LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetMonitorInfoW, MonitorFromPoint, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HBRUSH, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, RGBQUAD,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION,
    NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    LoadCursorW,
    LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu, TranslateMessage, GWLP_USERDATA,
    HCURSOR, HICON, HMENU, ICONINFO, IDC_ARROW, IDI_APPLICATION, MF_CHECKED, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, MSG, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_TOPALIGN, TRACK_POPUP_MENU_FLAGS, WNDCLASSW, WNDCLASS_STYLES,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WM_APP, WM_CONTEXTMENU, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_NULL, WM_SETTINGCHANGE, WM_TIMER,
};
use windows::core::{w, BOOL, PCWSTR};

use crate::focus_track;
use crate::present;
use crate::switch_layout;

pub const WM_TRAYICON: u32 = WM_APP + 5;
pub const TIMER_HIDE: u32 = 1;
pub const TIMER_ANIM: u32 = 2;
pub const TIMER_LAYOUT: u32 = 3;

/// `NIN_KEYSELECT` is `WM_USER + 1`. windows 0.61 does not export it.
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const ICON_ID: u32 = 1;
const CMD_RUN_AT_STARTUP: usize = 1;
const CMD_QUIT: usize = 2;
const CMD_COLOR: usize = 10;
const CMD_COLOR_LAST: usize = CMD_COLOR + 3;
const CMD_AUTO: usize = 14;
const CMD_PRACTICE: usize = 15;
const CMD_GLASS: usize = 16;
const CMD_PERSONAL: usize = 17;
const CMD_RESET_PERSONAL: usize = 18;
const LIGHT_PILL: (u8, u8, u8) = (0xF4, 0xF4, 0xF5);

pub static TRAY_HWND: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

static FOREGROUND_ICON_RETRY: AtomicBool = AtomicBool::new(false);

pub enum MutexStatus {
    Created(HANDLE),
    AlreadyRunning,
    Failed,
}

struct Session {
    mutex: HANDLE,
    tray: HWND,
    pill: HWND,
    icon: HICON,
    destroy_icon: bool,
    icon_added: bool,
    taskbar_created: u32,
    in_menu: bool,
    cleaned: bool,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        lpmutexattributes: *mut c_void,
        binitialowner: i32,
        lpname: *const u16,
    ) -> *mut c_void;
}

// Session-lock/unlock broadcasts require registering the top-level tray
// window with WTS. Declared directly so no Cargo feature changes are needed.
#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> BOOL;
    fn WTSUnRegisterSessionNotification(hwnd: HWND) -> BOOL;
}

/// `NOTIFY_FOR_THIS_SESSION`.
const NOTIFY_FOR_THIS_SESSION: u32 = 0;

pub unsafe fn create_mutex() -> MutexStatus {
    unsafe {
        let mut name: Vec<u16> = "Local\\LngPill".encode_utf16().collect();
        name.push(0);
        let raw = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if raw.is_null() {
            return MutexStatus::Failed;
        }
        let mutex = HANDLE(raw);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            MutexStatus::AlreadyRunning
        } else {
            MutexStatus::Created(mutex)
        }
    }
}

pub unsafe fn create_tray_window(instance: HINSTANCE) -> Option<HWND> {
    unsafe {
        if !register_tray_class(instance) {
            return None;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("LngTray"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?;
        // Best-effort: WM_WTSSESSION_CHANGE is only delivered after a
        // successful registration; WM_POWERBROADCAST is broadcast regardless.
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        TRAY_HWND.store(hwnd.0, Ordering::Release);
        Some(hwnd)
    }
}

pub unsafe fn abandon_tray_window(hwnd: HWND) {
    unsafe {
        if hwnd.is_invalid() {
            return;
        }
        TRAY_HWND.store(std::ptr::null_mut(), Ordering::Release);
        let _ = WTSUnRegisterSessionNotification(hwnd);
        let _ = DestroyWindow(hwnd);
    }
}

pub unsafe fn run(mutex: HANDLE, tray: HWND, pill: HWND) -> ExitCode {
    unsafe {
        let mut session = Session {
            mutex,
            tray,
            pill,
            icon: HICON::default(),
            destroy_icon: false,
            icon_added: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            in_menu: false,
            cleaned: false,
        };
        let session = &mut session as *mut Session;
        SetWindowLongPtrW((*session).tray, GWLP_USERDATA, session as isize);
        present::startup();
        focus_track::install();
        crate::auto_edit::enable(crate::glass::preference(crate::glass::AUTO)==1);
        switch_layout::advise();
        add_icon(session);
        let code = pump();
        shutdown(session);
        code
    }
}

unsafe fn register_tray_class(instance: HINSTANCE) -> bool {
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR(std::ptr::null_mut()));
        let class = WNDCLASSW {
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON::default(),
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: w!("LngTray"),
        };
        RegisterClassW(&class) != 0
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == focus_track::WM_APP_UIA {
            focus_track::on_uia();
            return LRESULT(0);
        }
        let session = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Session;
        if session.is_null() || (*session).cleaned {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_TIMER && wparam.0 == TIMER_HIDE as usize {
            focus_track::on_hide_timer();
            return LRESULT(0);
        }
        if msg == focus_track::WM_APP_WAKE {
            let foreground = focus_track::on_wake();
            retry_icon_on_foreground(session, foreground);
            return LRESULT(0);
        }
        if msg == switch_layout::WM_APP_LAYOUT || (msg == WM_TIMER && wparam.0 == TIMER_LAYOUT as usize) {
            switch_layout::on_layout_msg();
            return LRESULT(0);
        }
        let taskbar = (*session).taskbar_created;
        if taskbar != 0 && msg == taskbar {
            add_icon(session);
            return LRESULT(0);
        }
        if msg == WM_TIMER && wparam.0 == TIMER_ANIM as usize {
            present::on_anim_frame();
            return LRESULT(0);
        }
        if msg == present::WM_APP_ACCENT {
            present::on_accent();
            replace_icon(session);
            return LRESULT(0);
        }
        if msg == WM_SETTINGCHANGE {
            present::on_motion_settings_change();
        }
        if msg == WM_SETTINGCHANGE || msg == 0x0015 || msg == 0x031A {
            let _ = PostMessageW(
                Some(hwnd),
                present::WM_APP_ACCENT,
                WPARAM(0),
                LPARAM(0),
            );
            return LRESULT(0);
        }
        if msg == WM_DISPLAYCHANGE || msg == WM_DPICHANGED {
            present::on_display_change();
            return LRESULT(0);
        }
        if msg == present::WM_POWERBROADCAST_RAW {
            present::on_power_session_change(msg, wparam.0);
            return LRESULT(1);
        }
        if msg == present::WM_WTSSESSION_CHANGE_RAW {
            present::on_power_session_change(msg, wparam.0);
            return LRESULT(0);
        }
        if msg == WM_TRAYICON {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == NIN_SELECT || event == NIN_KEYSELECT || event == WM_CONTEXTMENU {
                // Version 4 stores the anchor in wParam and the event in the low word of lParam.
                let (x, y) = signed_words(wparam.0 as u32);
                open_menu(session, x, y);
            }
            return LRESULT(0);
        }
        if msg == WM_CONTEXTMENU {
            let (x, y) = signed_words(lparam.0 as u32);
            open_menu(session, x, y);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn signed_words(packed: u32) -> (i32, i32) {
    let x = packed as u16 as i16 as i32;
    let y = (packed >> 16) as u16 as i16 as i32;
    (x, y)
}

unsafe fn open_menu(session: *mut Session, x: i32, y: i32) {
    unsafe {
        if (*session).in_menu || (*session).cleaned {
            return;
        }
        (*session).in_menu = true;
        let tray = (*session).tray;
        let Some(menu) = CreatePopupMenu().ok() else {
            (*session).in_menu = false;
            return;
        };
        if !fill_menu(menu) {
            let _ = DestroyMenu(menu);
            (*session).in_menu = false;
            return;
        }
        // The WinEvent hook skips our own process, so bringing the tray
        // window foreground for the popup menu does not emit a foreground
        // notification to focus_track. Revoke pill interaction and hide it
        // explicitly before the menu can be painted over it.
        present::cancel_interaction();
        present::hide();
        // The foreground attempt is required so clicking outside dismisses
        // the popup menu. If Windows denies it (for example, background
        // foreground-lock rules), the menu can still be tracked, so proceed.
        let _foreground = SetForegroundWindow(tray).as_bool();
        let cmd = TrackPopupMenu(menu, popup_flags(x, y), x, y, Some(0), tray, None).0 as usize;
        let _ = PostMessageW(Some(tray), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        (*session).in_menu = false;
        if (*session).cleaned {
            return;
        }
        match cmd {
            CMD_COLOR..=CMD_COLOR_LAST => {
                if crate::glass::save(crate::glass::PALETTE,(cmd-CMD_COLOR) as u32) {
                    present::on_accent();
                    replace_icon(session);
                }
            }
            CMD_PRACTICE => {
                if let Ok(exe)=std::env::current_exe() {
                    let _=std::process::Command::new(exe).arg("--practice").spawn();
                }
            }
            CMD_AUTO => {
                let current = crate::glass::preference(crate::glass::AUTO);
                if crate::glass::save(crate::glass::AUTO,u32::from(current!=1)) {
                    crate::auto_edit::enable(current!=1);
                    crate::personal_host::refresh();
                    present::clear_edit_cue();
                }
            }
            CMD_PERSONAL => {
                if crate::glass::preference(crate::glass::AUTO) == 1 {
                    let enabled = crate::personal_host::learning_enabled_preference();
                    let _ = crate::personal_host::set_learning_enabled(!enabled);
                }
            }
            CMD_RESET_PERSONAL => crate::personal_host::reset_learning(),
            CMD_GLASS => {
                let disabled = crate::glass::preference(crate::glass::FLAT)==1;
                if crate::glass::save(crate::glass::FLAT,u32::from(!disabled)) {
                    present::on_accent();
                }
            }
            CMD_RUN_AT_STARTUP => toggle_autostart(),
            CMD_QUIT => quit(session),
            _ => {}
        }
    }
}

unsafe fn fill_menu(menu: HMENU) -> bool {
    unsafe {
        let selected=crate::glass::preference(crate::glass::PALETTE);
        let flags=|checked| if checked {MF_STRING | MF_CHECKED} else {MF_STRING};
        let personal_flags = if crate::glass::preference(crate::glass::AUTO) != 1 {
            MF_STRING | MF_GRAYED
        } else {
            flags(crate::personal_host::learning_effective())
        };
        for (index,name) in [w!("Glacier"),w!("Jade"),w!("Iris"),w!("Windows accent")].into_iter().enumerate(){
            if AppendMenuW(menu,flags(selected==index as u32),CMD_COLOR+index,name).is_err(){return false}
        }
        if AppendMenuW(menu,flags(crate::glass::preference(crate::glass::FLAT)!=1),CMD_GLASS,w!("Glass refraction")).is_err()
            || AppendMenuW(menu,MF_SEPARATOR,0,PCWSTR::null()).is_err()
            || AppendMenuW(menu,flags(crate::glass::preference(crate::glass::AUTO)==1),CMD_AUTO,w!("Auto-correct EN ↔ RU across apps")).is_err()
            || AppendMenuW(menu,personal_flags,CMD_PERSONAL,w!("Learn my corrections locally")).is_err()
            || AppendMenuW(menu,MF_STRING,CMD_RESET_PERSONAL,w!("Reset learned corrections")).is_err()
            || AppendMenuW(menu,MF_STRING,CMD_PRACTICE,w!("Typing test…")).is_err()
            || AppendMenuW(menu,MF_SEPARATOR,0,PCWSTR::null()).is_err(){return false}
        let run_flags = if autostart_checked() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        AppendMenuW(
            menu,
            run_flags,
            CMD_RUN_AT_STARTUP,
            w!("Run at startup"),
        )
        .is_ok()
            && AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()).is_ok()
            && AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit")).is_ok()
    }
}

fn popup_flags(x: i32, y: i32) -> TRACK_POPUP_MENU_FLAGS {
    let mut flags = TPM_RETURNCMD | TPM_NONOTIFY;
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return flags;
        }
        let work = info.rcWork;
        let (right, bottom) = menu_align(x, y, work.left, work.top, work.right, work.bottom);
        flags |= if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        flags |= if bottom {
            TPM_BOTTOMALIGN
        } else {
            TPM_TOPALIGN
        };
    }
    flags
}

pub(crate) fn menu_align(x: i32, y: i32, left: i32, top: i32, right: i32, bottom: i32) -> (bool, bool) {
    let mid_x = left + (right - left) / 2;
    let mid_y = top + (bottom - top) / 2;
    (x >= mid_x, y >= mid_y)
}

unsafe fn quit(session: *mut Session) {
    unsafe {
        shutdown(session);
        PostQuitMessage(0);
    }
}

unsafe fn shutdown(session: *mut Session) {
    unsafe {
        if (*session).cleaned {
            return;
        }
        (*session).cleaned = true;
        crate::auto_edit::enable(false);
        focus_track::shutdown();
        switch_layout::unadvise();
        present::release();
        let tray = (*session).tray;
        let pill = (*session).pill;
        let mutex = (*session).mutex;
        let icon = (*session).icon;
        let destroy_icon = (*session).destroy_icon;

        if !tray.is_invalid() {
            let nid = notify_data(tray, icon);
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        (*session).icon_added = false;
        if destroy_icon && !icon.is_invalid() {
            let _ = DestroyIcon(icon);
        }
        (*session).icon = HICON::default();
        (*session).destroy_icon = false;

        if !pill.is_invalid() {
            present::clear_pill_hwnd();
            (*session).pill = HWND::default();
            let _ = DestroyWindow(pill);
        }
        if !tray.is_invalid() {
            TRAY_HWND.store(std::ptr::null_mut(), Ordering::Release);
            (*session).tray = HWND::default();
            let _ = WTSUnRegisterSessionNotification(tray);
            let _ = SetWindowLongPtrW(tray, GWLP_USERDATA, 0);
            let _ = DestroyWindow(tray);
        }
        if !mutex.is_invalid() {
            let _ = CloseHandle(mutex);
            (*session).mutex = HANDLE::default();
        }
    }
}

unsafe fn pump() -> ExitCode {
    unsafe {
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, None, 0, 0).0;
            if status == 0 {
                return if msg.wParam.0 == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(msg.wParam.0 as u8)
                };
            }
            if status < 0 {
                return ExitCode::from(1);
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn retry_icon_on_foreground(session: *mut Session, saw_foreground: bool) {
    unsafe {
        if !saw_foreground || (*session).cleaned || (*session).icon_added {
            return;
        }
        if FOREGROUND_ICON_RETRY.swap(true, Ordering::AcqRel) {
            return;
        }
        add_icon(session);
    }
}

unsafe fn add_icon(session: *mut Session) {
    unsafe {
        if (*session).cleaned {
            return;
        }
        if (*session).icon.is_invalid() {
            let (icon, owned) = load_icon();
            (*session).icon = icon;
            (*session).destroy_icon = owned;
        }
        let tray = (*session).tray;
        let icon = (*session).icon;
        if tray.is_invalid() || icon.is_invalid() {
            return;
        }
        let mut nid = notify_data(tray, icon);
        // NIM_ADD is retried on TaskbarCreated and once on the first foreground event.
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            return;
        }
        (*session).icon_added = true;
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

unsafe fn replace_icon(session: *mut Session) {
    unsafe {
        if (*session).cleaned {
            return;
        }
        let (icon, owned) = load_icon();
        if icon.is_invalid() {
            return;
        }
        let old = (*session).icon;
        let old_owned = (*session).destroy_icon;
        (*session).icon = icon;
        (*session).destroy_icon = owned;
        if (*session).icon_added {
            let mut nid = notify_data((*session).tray, icon);
            nid.uFlags = NIF_ICON;
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
        if old_owned && !old.is_invalid() && old.0 != icon.0 {
            let _ = DestroyIcon(old);
        }
    }
}

fn immersive_color_set(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    let expected = "ImmersiveColorSet";
    let ptr = lparam.0 as *const u16;
    unsafe {
        for (index, unit) in expected.encode_utf16().enumerate() {
            if *ptr.add(index) != unit {
                return false;
            }
        }
        *ptr.add(expected.len()) == 0
    }
}

fn notify_data(tray: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = tray;
    nid.uID = ICON_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = icon;
    let mut index = 0;
    for unit in "Layout at the caret".encode_utf16() {
        if index + 1 >= nid.szTip.len() {
            break;
        }
        nid.szTip[index] = unit;
        index += 1;
    }
    nid.szTip[index] = 0;
    nid
}

fn load_icon() -> (HICON, bool) {
    unsafe {
        if let Some(icon) = build_pill_icon() {
            return (icon, true);
        }
        match LoadIconW(None, IDI_APPLICATION) {
            Ok(icon) => (icon, false),
            Err(_) => (HICON::default(), false),
        }
    }
}

unsafe fn build_pill_icon() -> Option<HICON> {
    unsafe {
        let accent = present::accent_fill();
        let pixels32 = draw_pill_icon(32, accent);
        let pixels16 = draw_pill_icon(16, accent);
        let icon32 = hicon_from_pixels(32, &pixels32);
        let icon16 = hicon_from_pixels(16, &pixels16);
        let small = GetSystemMetrics(SM_CXSMICON);
        if small <= 16 {
            match (icon16, icon32) {
                (Some(icon), Some(other)) => {
                    let _ = DestroyIcon(other);
                    Some(icon)
                }
                (Some(icon), None) => Some(icon),
                (None, large) => large,
            }
        } else {
            match (icon32, icon16) {
                (Some(icon), Some(other)) => {
                    let _ = DestroyIcon(other);
                    Some(icon)
                }
                (Some(icon), None) => Some(icon),
                (None, small_icon) => small_icon,
            }
        }
    }
}

unsafe fn hicon_from_pixels(size: i32, pixels: &[u8]) -> Option<HICON> {
    unsafe {
        let color = create_dib(size, pixels)?;
        let row_bytes = (((size + 15) / 16) * 2) as usize;
        let mask_bytes = vec![0u8; row_bytes * size as usize];
        let mask = CreateBitmap(
            size,
            size,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const c_void),
        );
        if mask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ::from(color));
            return None;
        }
        let info = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(HGDIOBJ::from(color));
        let _ = DeleteObject(HGDIOBJ::from(mask));
        icon
    }
}

unsafe fn create_dib(size: i32, pixels: &[u8]) -> Option<HBITMAP> {
    unsafe {
        let byte_count = (size as usize)
            .checked_mul(size as usize)?
            .checked_mul(4)?;
        if size <= 0 || pixels.len() < byte_count {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: byte_count as u32,
                ..BITMAPINFOHEADER::default()
            },
            bmiColors: [RGBQUAD::default()],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ::from(bitmap));
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, byte_count);
        Some(bitmap)
    }
}

pub(crate) fn draw_pill_icon(size: i32, accent: (u8, u8, u8)) -> Vec<u8> {
    if size <= 0 {
        return Vec::new();
    }
    let size_f = size as f32;
    let (outer, inner) = icon_capsules(size_f);
    let mut pixels = vec![0u8; (size as usize) * (size as usize) * 4];
    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let light = cover(
                LIGHT_PILL,
                capsule_coverage(px, py, outer.0, outer.1, outer.2, outer.3),
            );
            let capsule = cover(
                accent,
                capsule_coverage(px, py, inner.0, inner.1, inner.2, inner.3),
            );
            let mixed = over(light, capsule);
            let index = ((y * size + x) * 4) as usize;
            let alpha = mixed[3];
            pixels[index] = scale_channel(mixed[2], alpha);
            pixels[index + 1] = scale_channel(mixed[1], alpha);
            pixels[index + 2] = scale_channel(mixed[0], alpha);
            pixels[index + 3] = scale_channel(255.0, alpha);
        }
    }
    pixels
}

fn icon_capsules(size: f32) -> ((f32, f32, f32, f32), (f32, f32, f32, f32)) {
    let cy = size * 0.5;
    let outer_r = size * 0.18;
    let margin = size * 0.12;
    let outer = (margin + outer_r, size - margin - outer_r, cy, outer_r);
    let inner = (size * 0.40, size * 0.60, cy, size * 0.11);
    (outer, inner)
}

fn capsule_coverage(px: f32, py: f32, x0: f32, x1: f32, cy: f32, radius: f32) -> f32 {
    let (lo, hi) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let qx = px.clamp(lo, hi);
    let dx = px - qx;
    let dy = py - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    (radius - dist + 0.5).clamp(0.0, 1.0)
}

fn cover(color: (u8, u8, u8), coverage: f32) -> [f32; 4] {
    [
        color.0 as f32,
        color.1 as f32,
        color.2 as f32,
        coverage.clamp(0.0, 1.0),
    ]
}

fn over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    let out_a = src[3] + dst[3] * (1.0 - src[3]);
    if out_a <= f32::EPSILON {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let inv = 1.0 - src[3];
    [
        (src[0] * src[3] + dst[0] * dst[3] * inv) / out_a,
        (src[1] * src[3] + dst[1] * dst[3] * inv) / out_a,
        (src[2] * src[3] + dst[2] * dst[3] * inv) / out_a,
        out_a,
    ]
}

fn scale_channel(channel: f32, alpha: f32) -> u8 {
    (channel * alpha).round().clamp(0.0, 255.0) as u8
}

fn autostart_checked() -> bool {
    match (run_value(), current_exe_path()) {
        (Some(registered), Some(current)) => same_exe_path(&registered, &current),
        _ => false,
    }
}

fn toggle_autostart() {
    set_autostart(!autostart_checked());
}

fn set_autostart(enable: bool) {
    unsafe {
        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut key,
        );
        if status != ERROR_SUCCESS || key.is_invalid() {
            return;
        }
        if enable {
            if let Some(path) = current_exe_path() {
                let mut quoted = String::with_capacity(path.len() + 2);
                quoted.push('"');
                quoted.push_str(&path);
                quoted.push('"');
                let mut wide: Vec<u16> = quoted.encode_utf16().collect();
                wide.push(0);
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(key, w!("Lng"), Some(0), REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(key, w!("Lng"));
        }
        let _ = RegCloseKey(key);
    }
}

fn run_value() -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        let mut bytes = (buf.len() * 2) as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            w!("Lng"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut bytes),
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut nchars = (bytes as usize) / 2;
        if nchars > buf.len() {
            nchars = buf.len();
        }
        let end = buf[..nchars].iter().position(|&unit| unit == 0).unwrap_or(nchars);
        String::from_utf16(&buf[..end]).ok()
    }
}

fn current_exe_path() -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        let written = GetModuleFileNameW(None, &mut buf);
        if written == 0 {
            return None;
        }
        let n = written as usize;
        if n >= buf.len() {
            return None;
        }
        String::from_utf16(&buf[..n]).ok()
    }
}

pub(crate) fn same_exe_path(registered: &str, current: &str) -> bool {
    eq_ignore_case(unquote_run_value(registered), current)
}

fn unquote_run_value(value: &str) -> &str {
    let value = value.trim_end_matches('\0');
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn eq_ignore_case(left: &str, right: &str) -> bool {
    left.chars()
        .flat_map(|ch| ch.to_lowercase())
        .eq(right.chars().flat_map(|ch| ch.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::{draw_pill_icon, menu_align, same_exe_path};

    #[test]
    fn autostart_match_strips_one_quote_pair_and_ignores_case() {
        assert!(same_exe_path(
            r#""C:\Tools\Lng.exe""#,
            r"c:\tools\lng.exe"
        ));
        assert!(same_exe_path(r"C:\Tools\Lng.exe", r"c:\tools\lng.exe"));
        assert!(!same_exe_path(
            r#""C:\Other\Lng.exe""#,
            r"C:\Tools\Lng.exe"
        ));
        assert!(!same_exe_path(
            r#""C:\Tools\Lng.exe"#,
            r"C:\Tools\Lng.exe"
        ));
    }

    #[test]
    fn menu_aligns_to_the_half_of_the_work_area() {
        assert_eq!(menu_align(10, 10, 0, 0, 100, 100), (false, false));
        assert_eq!(menu_align(80, 90, 0, 0, 100, 100), (true, true));
        assert_eq!(menu_align(50, 49, 0, 0, 100, 100), (true, false));
    }

    #[test]
    fn pill_icon_has_light_body_and_accent_capsule() {
        let accent = (0x00, 0x78, 0xD4);
        let pixels = draw_pill_icon(32, accent);
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert_eq!(draw_pill_icon(16, accent).len(), 16 * 16 * 4);
        assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
        assert_eq!(pixel(&pixels, 32, 16, 16), [accent.2, accent.1, accent.0, 255]);
        assert_eq!(pixel(&pixels, 32, 6, 16), [0xF5, 0xF4, 0xF4, 255]);
    }

    fn pixel(buf: &[u8], size: i32, x: i32, y: i32) -> [u8; 4] {
        let index = ((y * size + x) * 4) as usize;
        [buf[index], buf[index + 1], buf[index + 2], buf[index + 3]]
    }
}
