#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types, dead_code)]
#[macro_export]
macro_rules! w {
    ($s:literal) => { $crate::core::PCWSTR(concat!($s, "\0").as_ptr() as *const u16) };
}
pub mod core {
    pub use crate::w;
    #[derive(Clone, Copy)]
    pub struct PCWSTR(pub *const u16);
}

pub struct Bool(pub i32);
impl Bool {
    pub fn as_bool(self) -> bool { self.0 != 0 }
}
pub const TRUE: Bool = Bool(1);
pub const FALSE: Bool = Bool(0);

pub mod Win32 {
    pub mod Foundation {
        use std::ffi::c_void;
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct RECT { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct HWND(pub *mut c_void);
        unsafe impl Send for HWND {}
        unsafe impl Sync for HWND {}
    }
    pub mod Graphics {
        pub mod Gdi {
            use super::super::super::Bool;
            use super::super::Foundation::{HWND, RECT};
            use std::cell::RefCell;
            use std::ffi::c_void;

            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct HDC(pub *mut c_void);
            unsafe impl Send for HDC {}
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct HBITMAP(pub *mut c_void);
            unsafe impl Send for HBITMAP {}
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct HGDIOBJ(pub *mut c_void);
            unsafe impl Send for HGDIOBJ {}
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
            pub struct HMONITOR(pub *mut c_void);
            unsafe impl Send for HMONITOR {}
            impl From<HBITMAP> for HGDIOBJ { fn from(b: HBITMAP) -> Self { HGDIOBJ(b.0) } }
            impl HDC { pub fn is_invalid(&self) -> bool { self.0.is_null() } }
            impl HBITMAP { pub fn is_invalid(&self) -> bool { self.0.is_null() } }
            impl HGDIOBJ { pub fn is_invalid(&self) -> bool { self.0.is_null() } }
            impl HMONITOR { pub fn is_invalid(&self) -> bool { self.0.is_null() } }

            pub struct DibData {
                pub width: i32,
                pub height: i32,
                pub pixels: Vec<[u8; 4]>,
            }
            thread_local! {
                static DIBS: RefCell<Vec<Box<DibData>>> = RefCell::new(Vec::new());
                static DCS: RefCell<Vec<Option<*mut c_void>>> = RefCell::new(Vec::new());
            }
            pub struct Device { pub selected: Option<*mut c_void> }

            pub fn alloc_dib(width: i32, height: i32) -> (*mut c_void, *mut c_void) {
                let data = Box::new(DibData {
                    width, height,
                    pixels: vec![[0u8; 4]; (width.max(1) * height.max(1)) as usize],
                });
                let ptr = &*data as *const DibData as *mut c_void;
                DIBS.with(|d| d.borrow_mut().push(data));
                let bits = DIBS.with(|d| {
                    let v = d.borrow();
                    let data = v.iter().find(|x| &***x as *const DibData as *mut c_void == ptr).unwrap();
                    data.pixels.as_ptr() as *mut c_void
                });
                (ptr, bits)
            }

            #[repr(C)]
            #[derive(Clone, Copy, Default)]
            pub struct BITMAPINFOHEADER {
                pub biSize: u32, pub biWidth: i32, pub biHeight: i32,
                pub biPlanes: u16, pub biBitCount: u16, pub biCompression: u32,
                pub biSizeImage: u32, pub biXPelsPerMeter: i32, pub biYPelsPerMeter: i32,
                pub biClrUsed: u32, pub biClrImportant: u32,
            }
            #[repr(C)]
            #[derive(Clone, Copy, Default)]
            pub struct RGBQUAD { pub rgbBlue: u8, pub rgbGreen: u8, pub rgbRed: u8, pub rgbReserved: u8 }
            #[repr(C)]
            #[derive(Clone, Copy, Default)]
            pub struct BITMAPINFO { pub bmiHeader: BITMAPINFOHEADER, pub bmiColors: [RGBQUAD; 1] }
            pub struct BITMAPINFO_FIX { pub bmiHeader: BITMAPINFOHEADER }
            pub struct BiCompression(pub u32);
            pub const BI_RGB: BiCompression = BiCompression(0);
            pub const DIB_RGB_COLORS: u32 = 0;
            pub const SRCCOPY: u32 = 0x00CC0020;
            pub const HALFTONE: i32 = 4;

            pub unsafe fn CreateDIBSection(
                _hdc: Option<HDC>, pbmi: *const BITMAPINFO, _usage: u32,
                bits: *mut *mut c_void, _section: Option<*mut c_void>, _offset: u32,
            ) -> Result<HBITMAP, ()> {
                let info = &*pbmi;
                let width = info.bmiHeader.biWidth;
                let height = info.bmiHeader.biHeight.abs();
                let (dib, pixels) = alloc_dib(width, height);
                *bits = pixels;
                Ok(HBITMAP(dib))
            }
            pub unsafe fn CreateCompatibleDC(_src: Option<HDC>) -> HDC {
                let dev = Box::new(Device { selected: None });
                HDC(Box::into_raw(dev) as *mut c_void)
            }
            pub unsafe fn SelectObject(dc: HDC, obj: HGDIOBJ) -> HGDIOBJ {
                let dev = &mut *(dc.0 as *mut Device);
                let old = match dev.selected {
                    Some(prev) => HGDIOBJ(prev),
                    None => HGDIOBJ(1 as *mut c_void),
                };
                dev.selected = Some(obj.0);
                old
            }
            pub unsafe fn DeleteObject(_obj: HGDIOBJ) -> Bool { Bool(1) }
            pub unsafe fn DeleteDC(dc: HDC) -> Bool {
                if !dc.0.is_null() { drop(Box::from_raw(dc.0 as *mut Device)); }
                Bool(1)
            }
            pub unsafe fn BitBlt(
                dst: HDC, x: i32, y: i32, w: i32, h: i32,
                src: Option<HDC>, sx: i32, sy: i32, _rop: u32,
            ) -> Result<(), ()> {
                let dst_dev = &*(dst.0 as *const Device);
                let src_dev = &*(src.unwrap().0 as *const Device);
                let dst_bmp = dst_dev.selected.ok_or(())?;
                let src_bmp = src_dev.selected.ok_or(())?;
                let (dst_ptr, src_ptr) = DIBS.with(|d| {
                    let v = d.borrow();
                    let mut dst_ptr: *const DibData = std::ptr::null();
                    let mut src_ptr: *const DibData = std::ptr::null();
                    for item in v.iter() {
                        let p = (&**item) as *const DibData;
                        if p as *mut c_void == dst_bmp { dst_ptr = p; }
                        if p as *mut c_void == src_bmp { src_ptr = p; }
                    }
                    (dst_ptr, src_ptr)
                });
                let dst_d = &*dst_ptr;
                let src_d = &*src_ptr;
                for row in 0..h {
                    for col in 0..w {
                        let dx = x + col;
                        let dy = y + row;
                        let sxx = sx + col;
                        let syy = sy + row;
                        if dx < 0 || dy < 0 || dx >= dst_d.width || dy >= dst_d.height
                            || sxx < 0 || syy < 0 || sxx >= src_d.width || syy >= src_d.height { continue; }
                        let di = (dy * dst_d.width + dx) as usize;
                        let si = (syy * src_d.width + sxx) as usize;
                        unsafe {
                            let dp = dst_d.pixels.as_ptr() as *mut [u8; 4];
                            let sp = src_d.pixels.as_ptr();
                            *dp.add(di) = *sp.add(si);
                        }
                    }
                }
                Ok(())
            }
            pub unsafe fn StretchBlt(
                _dst: HDC, _x: i32, _y: i32, _w: i32, _h: i32,
                _src: Option<HDC>, _sx: i32, _sy: i32, _sw: i32, _sh: i32, _rop: u32,
            ) -> Bool { Bool(1) }
            pub unsafe fn SetStretchBltMode(_dc: HDC, _mode: i32) -> i32 { 1 }
            pub unsafe fn SetBrushOrgEx(_dc: HDC, _x: i32, _y: i32, _prev: Option<*mut c_void>) -> Bool { Bool(1) }
            pub unsafe fn GdiFlush() -> Bool { Bool(1) }
            pub unsafe fn GetDC(_hwnd: Option<HWND>) -> HDC { HDC(std::ptr::null_mut()) }
            pub unsafe fn ReleaseDC(_hwnd: Option<HWND>, _dc: HDC) -> i32 { 1 }
            pub const COLOR_HIGHLIGHT: u32 = 13;
            pub const COLOR_HIGHLIGHTTEXT: u32 = 14;
            pub const COLOR_WINDOW: u32 = 5;
            pub const COLOR_WINDOWTEXT: u32 = 8;
            pub unsafe fn GetSysColor(id: u32) -> u32 { id }
            pub const MONITOR_DEFAULTTONULL: u32 = 0;
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub struct MONITORINFO { pub cbSize: u32, pub rcMonitor: RECT, pub rcWork: RECT, pub dwFlags: u32 }
            impl Default for MONITORINFO {
                fn default() -> Self { Self { cbSize: 0, rcMonitor: RECT::default(), rcWork: RECT::default(), dwFlags: 0 } }
            }
            pub unsafe fn MonitorFromRect(_rect: *const RECT, _flags: u32) -> HMONITOR { HMONITOR(1 as *mut c_void) }
            pub unsafe fn GetMonitorInfoW(monitor: HMONITOR, info: *mut MONITORINFO) -> Bool {
                if monitor.0.is_null() { return Bool(0); }
                (*info).rcMonitor = RECT { left: -100000, top: -100000, right: 100000, bottom: 100000 };
                Bool(1)
            }
        }
    }
    pub mod System {
        pub mod Registry {
            use crate::core::PCWSTR;
            use std::ffi::c_void;
            pub type HKEY = *mut c_void;
            pub const HKEY_CURRENT_USER: HKEY = std::ptr::null_mut();
            pub struct RegType(pub u32);
            pub const REG_DWORD: RegType = RegType(4);
            pub const RRF_RT_REG_DWORD: u32 = 0x10;
            pub unsafe fn RegGetValueW(
                _hkey: HKEY, _subkey: PCWSTR, _value: PCWSTR, _flags: u32,
                _type: Option<*mut c_void>, _data: Option<*mut c_void>, _size: Option<*mut u32>,
            ) -> Result<(), ()> { Err(()) }
            pub unsafe fn RegSetKeyValueW(
                _hkey: HKEY, _subkey: PCWSTR, _value: PCWSTR, _kind: u32,
                _data: Option<*const c_void>, _size: u32,
            ) -> Result<(), ()> { Err(()) }
        }
    }
    pub mod UI {
        pub mod Accessibility {
            #[derive(Clone, Copy)]
            pub struct HCF(pub u32);
            impl HCF { pub fn contains(self, other: HCF) -> bool { self.0 & other.0 != 0 } }
            pub const HCF_HIGHCONTRASTON: HCF = HCF(1);
            pub struct HIGHCONTRASTW { pub cbSize: u32, pub dwFlags: HCF }
            impl Default for HIGHCONTRASTW { fn default() -> Self { Self { cbSize: 0, dwFlags: HCF(0) } } }
        }
        pub mod WindowsAndMessaging {
            use super::super::super::Bool;
            use super::super::Foundation::{HWND, RECT};
            use crate::core::PCWSTR;
            #[derive(Clone, Copy)]
            pub struct SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(pub u32);
            pub const SPI_GETHIGHCONTRAST: u32 = 0x0042;
            pub unsafe fn SystemParametersInfoW(
                _action: u32, _param: u32, _pv: Option<*mut std::ffi::c_void>,
                _flags: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
            ) -> Result<(), ()> { Err(()) }
            pub unsafe fn GetForegroundWindow() -> HWND { HWND(std::ptr::null_mut()) }
            pub unsafe fn GetWindowDisplayAffinity(_hwnd: HWND, _affinity: *mut u32) -> Result<(), ()> { Err(()) }
            pub unsafe fn GetWindowRect(_hwnd: HWND, rect: *mut RECT) -> Result<(), ()> {
                *rect = RECT::default(); Ok(())
            }
            pub unsafe fn IsWindowVisible(_hwnd: HWND) -> Bool { Bool(0) }
            pub fn _unused(_: PCWSTR, _: Bool) {}
        }
    }
}
