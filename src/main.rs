#![windows_subsystem = "windows"]

// The TSF implement macro expects ::windows_core; use the windows re-export.
extern crate self as windows_core;
pub use windows::core::{
    imp, AsImpl, ComObject, ComObjectInner, ComObjectInterface, IInspectable,
    IInspectable_Vtbl, IUnknown, IUnknownImpl, Interface, InterfaceRef, StaticComObject,
    DYNAMIC_CAST_IID, GUID, HRESULT,
};

mod accent;
mod auto_edit;
mod backdrop;
mod focus_track;
mod glass;
mod correction;
mod edit_guard;
mod practice;
mod layout_codes;
mod pill_geom;
mod personal_host;
mod present;
mod switch_layout;
mod tray;

use std::process::ExitCode;

use windows::Win32::Foundation::{CloseHandle, HINSTANCE};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::core::PCWSTR;

fn main() -> ExitCode {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        if std::env::args_os().nth(1).is_some_and(|a|a=="--practice") {
            return if practice::open().is_ok() {ExitCode::SUCCESS} else {ExitCode::FAILURE};
        }

        let mutex = match tray::create_mutex() {
            tray::MutexStatus::AlreadyRunning => return ExitCode::SUCCESS,
            tray::MutexStatus::Failed => return ExitCode::from(1),
            tray::MutexStatus::Created(handle) => handle,
        };

        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            let _ = CloseHandle(mutex);
            return ExitCode::from(1);
        }

        let Some(instance) = module_instance() else {
            let _ = CloseHandle(mutex);
            CoUninitialize();
            return ExitCode::from(1);
        };

        let Some(tray_hwnd) = tray::create_tray_window(instance) else {
            let _ = CloseHandle(mutex);
            CoUninitialize();
            return ExitCode::from(1);
        };

        let Some(pill_hwnd) = present::create_pill_window(instance) else {
            tray::abandon_tray_window(tray_hwnd);
            let _ = CloseHandle(mutex);
            CoUninitialize();
            return ExitCode::from(1);
        };

        personal_host::startup();
        let code = tray::run(mutex, tray_hwnd, pill_hwnd);
        CoUninitialize();
        code
    }
}

unsafe fn module_instance() -> Option<HINSTANCE> {
    unsafe {
        let module = GetModuleHandleW(PCWSTR::null()).ok()?;
        Some(HINSTANCE(module.0))
    }
}
