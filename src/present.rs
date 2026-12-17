//! Direct2D pill. The WinEvent hook, UI Automation, and TSF are not installed here.

#![allow(dead_code)]

use std::ffi::c_void;
use std::cell::RefCell;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE};
use windows::Win32::UI::WindowsAndMessaging::{WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONUP, WM_MOUSEMOVE, WM_ENABLE, WM_KEYDOWN, WM_SHOWWINDOW};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use windows::core::{w, BOOL, IInspectable, IUnknown, Interface};
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_LAYER_OPTIONS_NONE,
    D2D1_LAYER_PARAMETERS, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Brush, ID2D1Factory, ID2D1Geometry, ID2D1RenderTarget,
    ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO,
    BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HBRUSH, HGDIOBJ, HMONITOR,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, RGBQUAD,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, KillTimer, LoadCursorW, PostMessageW, RegisterClassW,
    SetCursor, SetTimer, ShowWindow, UpdateLayeredWindow, HCURSOR, HICON, HTCLIENT, HTTRANSPARENT,
    IDC_ARROW, MA_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSW, WNDCLASS_STYLES,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_NCHITTEST, WM_SETCURSOR, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::core::PCWSTR;

use crate::accent;
use crate::layout_codes;
use crate::pill_geom::{self, HitSeg, Rect};
use crate::switch_layout::{self, FocusOwner};

pub const WM_APP_ACCENT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;

const WM_PREVIEW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 7;
const WM_MOUSELEAVE_LOCAL: u32 = 0x02A3;
const SHOW_MS: u64 = 140;
const HIDE_MS: u64 = 100;
const MOVE_MS: u64 = 160;
const FILL: (u8, u8, u8) = (0xF4, 0xF4, 0xF5);
const INACTIVE: (u8, u8, u8) = (0x6B, 0x6B, 0x70);
const HAIRLINE_ALPHA: f32 = 0.12;

pub static PILL_HWND: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

static PRESENTER: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HIT: AtomicPtr<HitSnap> = AtomicPtr::new(std::ptr::null_mut());
static ACCENT_READY: AtomicBool = AtomicBool::new(false);
static ACCENT_PACKED: AtomicU32 = AtomicU32::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

#[derive(Clone)]
pub struct PillLabel {
    pub text: String,
    pub request_hkl: Option<isize>,
}

pub fn clear_pill_hwnd() {
    PILL_HWND.store(std::ptr::null_mut(), Ordering::Release);
}

/// Accent capsule fill. WinRT wins when startup has read it; otherwise the registry, then the fallback.
pub fn accent_fill() -> (u8, u8, u8) {
    if ACCENT_READY.load(Ordering::Acquire) {
        unpack_accent(ACCENT_PACKED.load(Ordering::Acquire))
    } else if let Some(rgb) = read_registry_accent() {
        (rgb.r, rgb.g, rgb.b)
    } else {
        (0x00, 0x78, 0xD4)
    }
}

pub fn startup() {
    if !PRESENTER.load(Ordering::Acquire).is_null() {
        return;
    }
    let presenter = Box::new(Presenter::open());
    PRESENTER.store(Box::into_raw(presenter) as *mut c_void, Ordering::Release);
}

pub fn release() {
    cancel_interaction();
    let ptr = PRESENTER.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !ptr.is_null() {
        unsafe { drop(Box::from_raw(ptr as *mut Presenter)) };
    }
    free_hit();
}

pub fn set_labels(owner: FocusOwner, labels: Vec<PillLabel>, active: usize) {
    cancel_interaction();
    let _ = with_presenter(|presenter| {
        presenter.labels = labels;
        presenter.labels_owner = Some(owner);
        presenter.active = active;
        presenter.placed_owner = None;
        if !presenter.labels_ready() {
            presenter.begin_hide();
            return;
        }
        if presenter.on_screen && presenter.anchor_owner == Some(owner) {
            presenter.place_current(false, false);
        }
    });
}

pub fn show_at(anchor: Rect, cursor_fallback: bool) {
    let Some(owner) = switch_layout::active_owner() else {
        return;
    };
    let _ = with_presenter(|presenter| {
        presenter.anchor = anchor;
        presenter.cursor = cursor_fallback;
        presenter.anchor_owner = Some(owner);
        if !presenter.labels_ready() || !presenter.can_draw {
            return;
        }
        let fresh = !presenter.on_screen;
        let reversing = presenter.hiding;
        presenter.place_current(fresh, reversing);
    });
}

pub fn hide() {
    let _ = with_presenter(|presenter| presenter.begin_hide());
}

pub fn needs_reveal() -> bool {
    with_presenter(|presenter| !presenter.on_screen || presenter.hiding).unwrap_or(false)
}

pub fn on_accent() {
    let _ = with_presenter(|presenter| {
        let rgb = read_accent_sources(presenter.settings.as_ref());
        publish_accent(rgb);
        presenter.accent = rgb;
        presenter.letters_black = accent::capsule_text_is_black(accent::Rgb {
            r: rgb.0,
            g: rgb.1,
            b: rgb.2,
        });
        if presenter.on_screen {
            let now = ticks();
            let _ = presenter.redraw(now);
        }
    });
}

pub fn on_anim_frame() {
    let _ = with_presenter(|presenter| {
        if !presenter.on_screen {
            presenter.stop_timer();
            return;
        }
        let now = ticks();
        let _ = presenter.redraw(now);
        if presenter.hiding && presenter.opacity.arrived(now) {
            presenter.hide_now();
        }
        presenter.sync_timer(now);
    });
}

pub fn on_display_change() {
    let _ = with_presenter(|presenter| {
        if presenter.on_screen && presenter.anchor_owner.is_some() {
            presenter.place_current(false, false);
        }
    });
}

pub unsafe fn create_pill_window(instance: HINSTANCE) -> Option<HWND> {
    unsafe {
        if !register_pill_class(instance) {
            return None;
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("LngPill"),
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
        PILL_HWND.store(hwnd.0, Ordering::Release);
        Some(hwnd)
    }
}

#[derive(Clone, Copy, Debug)]
struct FrameMetrics {
    dpi: u32,
    outer_h: i32,
    capsule_h: i32,
    pad_x: i32,
    gap: i32,
    inset: i32,
    shadow_pad: i32,
    shadow_dy: i32,
    blur: i32,
    rise: i32,
    hairline: i32,
    font_px: f32,
}

#[derive(Clone, Copy, Debug)]
struct Travel {
    from: f64,
    to: f64,
    start_ms: u64,
    duration_ms: u64,
}

impl Travel {
    fn new(from: f64, to: f64, start_ms: u64, duration_ms: u64) -> Self {
        Self {
            from,
            to,
            start_ms,
            duration_ms,
        }
    }

    fn snap(value: f64, now: u64) -> Self {
        Self::new(value, value, now, 0)
    }

    fn sample(self, now: u64) -> f64 {
        if self.duration_ms == 0 {
            return self.to;
        }
        let elapsed = now.saturating_sub(self.start_ms);
        if elapsed >= self.duration_ms {
            return self.to;
        }
        let t = elapsed as f64 / self.duration_ms as f64;
        self.from + (self.to - self.from) * pill_geom::ease_out_cubic(t)
    }

    fn arrived(self, now: u64) -> bool {
        self.duration_ms == 0 || now.saturating_sub(self.start_ms) >= self.duration_ms
    }

    fn retarget(&mut self, now: u64, to: f64, duration_ms: u64) {
        let current = self.sample(now);
        *self = Self::new(current, to, now, duration_ms);
    }
}

#[derive(Clone, Debug)]
struct Seg {
    index: usize,
    x: i32,
    w: i32,
}

#[derive(Clone, Debug)]
struct BodyLayout {
    body_w: i32,
    body_h: i32,
    capsule_y: i32,
    capsule_h: i32,
    segs: Vec<Seg>,
}

impl Default for BodyLayout {
    fn default() -> Self {
        Self {
            body_w: 0,
            body_h: 0,
            capsule_y: 0,
            capsule_h: 0,
            segs: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct HitSnap {
    owner: FocusOwner,
    origin_x: i32,
    origin_y: i32,
    pill: Rect,
    segs: Vec<HitSeg>,
    active: usize,
    request_hkls: Vec<Option<isize>>,
}

impl HitSnap {
    fn segment_for(&self, current: Option<FocusOwner>, x: i32, y: i32) -> Option<usize> {
        if current != Some(self.owner) {
            return None;
        }
        pill_geom::hit_segment(x, y, self.pill, &self.segs)
    }

    fn switch_for(&self, current: Option<FocusOwner>, x: i32, y: i32) -> Option<(FocusOwner, isize)> {
        let index = self.segment_for(current, x, y)?;
        layout_codes::click_target(index, self.active)?;
        self.request_hkls.get(index).copied().flatten().map(|hkl| (self.owner, hkl))
    }
}

// UI-thread only. No OS capture calls while the cell is borrowed: capture
// changes can synchronously re-enter the window procedure.
thread_local! { static DRAG: RefCell<Option<Slide>> = const { RefCell::new(None) }; }

struct Slide {
    initial: HitSnap,
    preview: Option<usize>,
}

impl Slide {
    fn begin(snap: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<Self> {
        let index = snap.segment_for(current, x, y)?;
        (index == snap.active && snap.request_hkls.get(index).copied().flatten().is_some())
            .then(|| Self { initial: snap.clone(), preview: None })
    }

    fn valid(&self, frame: &HitSnap, current: Option<FocusOwner>) -> bool {
        self.initial == *frame && current == Some(frame.owner)
    }

    fn destination(&self, frame: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<usize> {
        if !self.valid(frame, current) { return None; }
        let i = frame.segment_for(current, x, y)?;
        (i != frame.active && frame.request_hkls.get(i).copied().flatten().is_some()).then_some(i)
    }

    fn finish(self, frame: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<(FocusOwner, isize)> {
        let i = self.destination(frame, current, x, y)?;
        Some((frame.owner, frame.request_hkls[i]?))
    }
}

fn preview_wake() {
    let hwnd = pill_hwnd();
    if !hwnd.0.is_null() { let _ = unsafe { PostMessageW(Some(hwnd), WM_PREVIEW, WPARAM(0), LPARAM(0)) }; }
}

fn release_local_capture() {
    let hwnd = pill_hwnd();
    if !hwnd.0.is_null() && unsafe { GetCapture() } == hwnd { let _ = unsafe { ReleaseCapture() }; }
}

pub(crate) fn cancel_interaction() {
    if DRAG.with(|slot| slot.borrow_mut().take()).is_some() {
        release_local_capture();
        preview_wake();
    }
}

fn motion(x: i32, y: i32, left: bool) {
    if !DRAG.with(|slot| slot.borrow().is_some()) { return; }
    if !left || unsafe { GetCapture() } != pill_hwnd() { cancel_interaction(); return; }
    let Some(snap) = hit_snapshot() else { cancel_interaction(); return; };
    let current = switch_layout::active_owner();
    let valid = DRAG.with(|slot| slot.borrow().as_ref().is_some_and(|g| g.valid(&snap, current)));
    if !valid { cancel_interaction(); return; }
    let changed = DRAG.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(slide) = slot.as_mut() else { return false; };
        let next = slide.destination(&snap, current, x, y);
        std::mem::replace(&mut slide.preview, next) != next
    });
    if changed { preview_wake(); }
}

fn finish_slide(x: i32, y: i32) {
    let Some(slide) = DRAG.with(|slot| slot.borrow_mut().take()) else { return; };
    let request = if unsafe { GetCapture() } == pill_hwnd() {
        hit_snapshot().and_then(|snap| slide.finish(&snap, switch_layout::active_owner(), x, y))
    } else { None };
    release_local_capture();
    preview_wake();
    if let Some((owner, hkl)) = request { switch_layout::request(owner, hkl); }
}

struct Dib {
    w: i32,
    h: i32,
    bitmap: HBITMAP,
    bits: *mut u8,
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ::from(self.bitmap));
                self.bitmap = HBITMAP::default();
                self.bits = std::ptr::null_mut();
            }
        }
    }
}

struct FrameGpu {
    w: u32,
    h: u32,
    target: ID2D1RenderTarget,
    bitmap: windows::Win32::Graphics::Imaging::IWICBitmap,
}

struct Presenter {
    frame: Option<FrameGpu>,
    format: Option<IDWriteTextFormat>,
    format_px: f32,
    dib: Option<Dib>,
    settings: Option<UISettings>,
    cookie: Option<i64>,
    d2d: Option<ID2D1Factory>,
    dwrite: Option<IDWriteFactory>,
    wic: Option<IWICImagingFactory>,
    weight: Option<DWRITE_FONT_WEIGHT>,
    can_draw: bool,
    accent: (u8, u8, u8),
    letters_black: bool,
    labels: Vec<PillLabel>,
    labels_owner: Option<FocusOwner>,
    active: usize,
    anchor: Rect,
    cursor: bool,
    anchor_owner: Option<FocusOwner>,
    placed_owner: Option<FocusOwner>,
    metrics: FrameMetrics,
    layout: BodyLayout,
    target_xy: (f64, f64),
    target_cap: (f64, f64),
    last_center: Option<(f64, f64)>,
    opacity: Travel,
    rise: Travel,
    cap_x: Travel,
    cap_w: Travel,
    win_x: Travel,
    win_y: Travel,
    hiding: bool,
    on_screen: bool,
    timer_on: bool,
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.stop_timer();
        if let (Some(settings), Some(cookie)) = (self.settings.as_ref(), self.cookie.take()) {
            let _ = settings.RemoveColorValuesChanged(cookie);
        }
    }
}

impl Presenter {
    fn open() -> Self {
        let d2d = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok() };
        let dwrite = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
        let wic = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None::<&IUnknown>, CLSCTX_INPROC_SERVER).ok()
        };
        let weight = dwrite.as_ref().and_then(choose_weight);
        let settings = UISettings::new().ok();
        let accent = read_accent_sources(settings.as_ref());
        publish_accent(accent);
        let cookie = settings.as_ref().and_then(|settings| {
            let handler = TypedEventHandler::<UISettings, IInspectable>::new(|_, _| {
                post_accent();
                Ok(())
            });
            settings.ColorValuesChanged(&handler).ok()
        });
        let now = ticks();
        Self {
            frame: None,
            format: None,
            format_px: 0.0,
            dib: None,
            settings,
            cookie,
            can_draw: d2d.is_some() && dwrite.is_some() && wic.is_some() && weight.is_some(),
            d2d,
            dwrite,
            wic,
            weight,
            accent,
            letters_black: accent::capsule_text_is_black(accent::Rgb {
                r: accent.0,
                g: accent.1,
                b: accent.2,
            }),
            labels: Vec::new(),
            labels_owner: None,
            active: 0,
            anchor: Rect { x: 0, y: 0, w: 0, h: 0 },
            cursor: false,
            anchor_owner: None,
            placed_owner: None,
            metrics: frame_metrics(96),
            layout: BodyLayout::default(),
            target_xy: (0.0, 0.0),
            target_cap: (0.0, 0.0),
            last_center: None,
            opacity: Travel::snap(0.0, now),
            rise: Travel::snap(0.0, now),
            cap_x: Travel::snap(0.0, now),
            cap_w: Travel::snap(0.0, now),
            win_x: Travel::snap(0.0, now),
            win_y: Travel::snap(0.0, now),
            hiding: false,
            on_screen: false,
            timer_on: false,
        }
    }

    fn labels_ready(&self) -> bool {
        !self.labels.is_empty() && self.active < self.labels.len()
    }

    fn place_current(&mut self, fresh: bool, reversing: bool) {
        // Even the timer/accent callbacks must not redraw failed placement
        // with new labels over a previous focus's measured geometry.
        self.placed_owner = None;
        let Some(owner) = self.anchor_owner.filter(|owner| Some(*owner) == self.labels_owner) else {
            return;
        };
        if !self.layout_now() {
            free_hit(); cancel_interaction();
            return;
        }
        self.placed_owner = Some(owner);
        let now = ticks();
        let (tx, ty) = self.target_xy;
        let (cx, cw) = self.target_cap;
        if fresh {
            let rise = self.metrics.rise.max(0) as f64;
            self.opacity = Travel::new(0.0, 1.0, now, SHOW_MS);
            self.rise = Travel::new(rise, 0.0, now, SHOW_MS);
            self.win_x = Travel::snap(tx, now);
            self.win_y = Travel::snap(ty, now);
            self.cap_x = Travel::snap(cx, now);
            self.cap_w = Travel::snap(cw, now);
            self.hiding = false;
        } else if reversing {
            self.opacity.retarget(now, 1.0, SHOW_MS);
            self.rise.retarget(now, 0.0, SHOW_MS);
            self.hiding = false;
            self.aim_motion(now, tx, ty, cx, cw);
        } else {
            self.aim_motion(now, tx, ty, cx, cw);
        }
        self.last_center = Some(anchor_center(self.anchor, self.cursor));
        if !self.redraw(now) {
            return;
        }
        if fresh || reversing {
            show_window();
            self.on_screen = true;
        }
        self.sync_timer(now);
    }

    fn aim_motion(&mut self, now: u64, tx: f64, ty: f64, cx: f64, cw: f64) {
        let snap = match self.last_center {
            Some(prev) => {
                let next = anchor_center(self.anchor, self.cursor);
                !eases_position(distance(prev, next), self.metrics.dpi)
            }
            None => true,
        };
        aim(&mut self.win_x, now, tx, MOVE_MS, snap);
        aim(&mut self.win_y, now, ty, MOVE_MS, snap);
        aim(&mut self.cap_x, now, cx, MOVE_MS, false);
        aim(&mut self.cap_w, now, cw, MOVE_MS, false);
    }

    fn begin_hide(&mut self) {
        cancel_interaction();
        free_hit();
        if !self.on_screen {
            return;
        }
        let now = ticks();
        let current = self.opacity.sample(now);
        if current <= 0.001 {
            self.hide_now();
            self.sync_timer(now);
            return;
        }
        self.opacity.retarget(now, 0.0, HIDE_MS);
        let frozen = self.rise.sample(now);
        self.rise = Travel::snap(frozen, now);
        self.hiding = true;
        let _ = self.redraw(now);
        self.sync_timer(now);
    }

    fn hide_now(&mut self) {
        let hwnd = pill_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.on_screen = false;
        self.hiding = false;
        self.placed_owner = None;
        free_hit();
    }

    fn layout_now(&mut self) -> bool {
        if !self.can_draw || !self.labels_ready() {
            return false;
        }
        let (dpi, work) = monitor_work(self.anchor, self.cursor);
        let mut metrics = frame_metrics(dpi);
        if !self.ensure_format(metrics.font_px) {
            return false;
        }
        let Some(widths) = self.measure_labels() else {
            return false;
        };
        let mut body = layout_body(&widths, &metrics);
        let mut scale = fit_scale(
            body.body_w.saturating_add(metrics.shadow_pad.saturating_mul(2)),
            body.body_h.saturating_add(metrics.shadow_pad.saturating_mul(2)),
            work.w,
            work.h,
        );
        if scale < 0.999 {
            metrics = scale_metrics(&metrics, scale);
            if !self.ensure_format(metrics.font_px) {
                return false;
            }
            let Some(widths) = self.measure_labels() else {
                return false;
            };
            body = layout_body(&widths, &metrics);
            scale = fit_scale(
                body.body_w.saturating_add(metrics.shadow_pad.saturating_mul(2)),
                body.body_h.saturating_add(metrics.shadow_pad.saturating_mul(2)),
                work.w,
                work.h,
            );
            if scale < 0.999 {
                metrics = scale_metrics(&metrics, scale);
                if !self.ensure_format(metrics.font_px) {
                    return false;
                }
                let Some(widths) = self.measure_labels() else {
                    return false;
                };
                body = layout_body(&widths, &metrics);
            }
        }
        if body.body_w <= 0 || body.body_h <= 0 || body.segs.is_empty() {
            return false;
        }
        let gap = if self.cursor {
            pill_geom::px(12, dpi)
        } else {
            pill_geom::px(8, dpi)
        };
        let (x, y) = pill_geom::place(&pill_geom::PlaceInput {
            anchor: self.anchor,
            cursor_fallback: self.cursor,
            pill_body: (body.body_w, body.body_h),
            shadow_pad: metrics.shadow_pad,
            work,
            gap,
        });
        self.target_cap = capsule_target(&body, self.active, metrics.shadow_pad);
        self.target_xy = (x as f64, y as f64);
        self.metrics = metrics;
        self.layout = body;
        true
    }

    fn ensure_format(&mut self, size: f32) -> bool {
        if size <= 0.0 {
            return false;
        }
        if self.format.is_some() && (self.format_px - size).abs() < 0.01 {
            return true;
        }
        let (Some(dwrite), Some(weight)) = (self.dwrite.clone(), self.weight) else {
            return false;
        };
        let format = unsafe {
            dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None::<&IDWriteFontCollection>,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
        };
        let Ok(format) = format else {
            return false;
        };
        unsafe {
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.format = Some(format);
        self.format_px = size;
        true
    }

    fn measure_labels(&self) -> Option<Vec<i32>> {
        let dwrite = self.dwrite.as_ref()?;
        let format = self.format.as_ref()?;
        let mut widths = Vec::with_capacity(self.labels.len());
        for label in &self.labels {
            widths.push(measure_text(dwrite, format, &label.text)?);
        }
        Some(widths)
    }

    fn redraw(&mut self, now: u64) -> bool {
        let ok = self.draw_once(now);
        if !ok { free_hit(); cancel_interaction(); }
        ok
    }

    fn draw_once(&mut self, now: u64) -> bool {
        let Some(owner) = self.placed_owner else {
            return false;
        };
        if !self.can_draw || self.layout.segs.is_empty() {
            return false;
        }
        let metrics = self.metrics;
        let pad = metrics.shadow_pad;
        let w = self.layout.body_w.saturating_add(pad.saturating_mul(2));
        let h = self.layout.body_h.saturating_add(pad.saturating_mul(2));
        if w <= 0 || h <= 0 || w > 16384 || h > 16384 {
            return false;
        }
        let rise_px = self.rise.sample(now).round().max(0.0) as i32;
        let opacity = self.opacity.sample(now).clamp(0.0, 1.0);
        let origin_x = self.win_x.sample(now).round() as i32;
        let origin_y = self.win_y.sample(now).round() as i32;
        let (pill, segs) = hit_ranges(pad, pad + rise_px, &self.layout, metrics.gap);
        let snap = HitSnap {
            owner,
            origin_x,
            origin_y,
            pill,
            segs,
            active: self.active,
            request_hkls: self.labels.iter().map(|label| label.request_hkl).collect(),
        };
        let (invalid, preview) = DRAG.with(|slot| match slot.borrow().as_ref() {
            Some(slide) if slide.valid(&snap, switch_layout::active_owner()) => (false, slide.preview),
            Some(_) => (true, None),
            None => (false, None),
        });
        if invalid { cancel_interaction(); }
        let (cap_x, cap_w) = preview.map(|i| capsule_target(&self.layout, i, pad))
            .unwrap_or((self.cap_x.sample(now), self.cap_w.sample(now)));
        let Some(mut pixels) = self.render_pixels(w, h, cap_x as f32, cap_w.max(0.0) as f32) else { return false; };
        shift_rows(&mut pixels, (w as usize) * 4, h as usize, rise_px.max(0) as usize);
        scale_premul(&mut pixels, opacity);
        let hiding = self.hiding;
        submit_frame(snap, || self.present_dib(&pixels, w, h, origin_x, origin_y), |s| {
            if hiding { free_hit(); } else { publish_hit(s); }
        })
    }

    fn render_pixels(&mut self, w: i32, h: i32, cap_x: f32, cap_w: f32) -> Option<Vec<u8>> {
        let metrics = self.metrics;
        let layout = self.layout.clone();
        let mut shadow = shadow_bitmap(w, h, metrics.shadow_pad, metrics.shadow_pad, &layout, &metrics);
        let frame = self.draw_frame(w, h, &layout, cap_x, cap_w)?;
        composite_over(&mut shadow, &frame);
        Some(shadow)
    }

    fn draw_frame(&mut self, w: i32, h: i32, layout: &BodyLayout, cap_x: f32, cap_w: f32) -> Option<Vec<u8>> {
        if !self.ensure_frame(w as u32, h as u32) {
            return None;
        }
        let target = self.frame.as_ref()?.target.clone();
        let bitmap = self.frame.as_ref()?.bitmap.clone();
        let factory = self.d2d.clone()?;
        let format = self.format.clone()?;
        let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        unsafe {
            target.BeginDraw();
            target.SetDpi(96.0, 96.0);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.Clear(Some(&clear));
            let painted = paint_frame(
                &target,
                &factory,
                &format,
                &self.metrics,
                layout,
                &self.labels,
                self.accent,
                self.letters_black,
                cap_x,
                cap_w,
            );
            let ended = target.EndDraw(None, None).is_ok();
            if !ended {
                self.frame = None;
            }
            if !painted || !ended {
                return None;
            }
            let stride = (w as u32) * 4;
            let mut buffer = vec![0u8; (stride as usize) * (h as usize)];
            (&*bitmap).CopyPixels(std::ptr::null(), stride, &mut buffer).ok()?;
            Some(buffer)
        }
    }

    fn ensure_frame(&mut self, w: u32, h: u32) -> bool {
        if let Some(frame) = &self.frame {
            if frame.w == w && frame.h == h {
                return true;
            }
        }
        let (Some(wic), Some(d2d)) = (self.wic.clone(), self.d2d.clone()) else {
            return false;
        };
        let Ok(bitmap) = (unsafe {
            wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
        }) else {
            return false;
        };
        let Some(target) = create_wic_target(&d2d, &bitmap) else {
            return false;
        };
        self.frame = Some(FrameGpu { w, h, target, bitmap });
        true
    }

    fn present_dib(&mut self, pixels: &[u8], w: i32, h: i32, x: i32, y: i32) -> bool {
        if !self.ensure_dib(w, h) {
            return false;
        }
        let Some(dib) = &self.dib else {
            return false;
        };
        let bitmap = dib.bitmap;
        let bits = dib.bits;
        let count = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if bits.is_null() || pixels.len() < count {
            return false;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits, count);
            layered_update(pill_hwnd(), bitmap, w, h, x, y)
        }
    }

    fn ensure_dib(&mut self, w: i32, h: i32) -> bool {
        if let Some(dib) = &self.dib {
            if dib.w == w && dib.h == h && !dib.bits.is_null() {
                return true;
            }
        }
        self.dib = create_dib(w, h);
        self.dib.is_some()
    }

    fn sync_timer(&mut self, now: u64) {
        let want = self.on_screen && !self.settled(now);
        if want == self.timer_on {
            return;
        }
        let raw = crate::tray::TRAY_HWND.load(Ordering::Acquire);
        if raw.is_null() {
            return;
        }
        let hwnd = HWND(raw);
        unsafe {
            if want {
                let id = SetTimer(Some(hwnd), crate::tray::TIMER_ANIM as usize, 16, None);
                self.timer_on = id != 0;
            } else {
                let _ = KillTimer(Some(hwnd), crate::tray::TIMER_ANIM as usize);
                self.timer_on = false;
            }
        }
    }

    fn settled(&self, now: u64) -> bool {
        self.opacity.arrived(now)
            && self.rise.arrived(now)
            && self.cap_x.arrived(now)
            && self.cap_w.arrived(now)
            && self.win_x.arrived(now)
            && self.win_y.arrived(now)
    }

    fn stop_timer(&mut self) {
        let raw = crate::tray::TRAY_HWND.load(Ordering::Acquire);
        if !raw.is_null() {
            unsafe {
                let _ = KillTimer(Some(HWND(raw)), crate::tray::TIMER_ANIM as usize);
            }
        }
        self.timer_on = false;
    }
}

fn frame_metrics(dpi: u32) -> FrameMetrics {
    let dpi = if dpi == 0 { 96 } else { dpi };
    FrameMetrics {
        dpi,
        outer_h: pill_geom::px(32, dpi),
        capsule_h: pill_geom::px(26, dpi),
        pad_x: pill_geom::px(10, dpi),
        gap: pill_geom::px(6, dpi),
        inset: pill_geom::px(3, dpi),
        shadow_pad: pill_geom::px(16, dpi),
        shadow_dy: pill_geom::px(2, dpi),
        blur: pill_geom::px(8, dpi),
        rise: pill_geom::px(4, dpi),
        hairline: pill_geom::px(1, dpi).max(1),
        font_px: pill_geom::px(12, dpi) as f32,
    }
}

fn scale_len(value: i32, scale: f64) -> i32 {
    if value <= 0 {
        return 0;
    }
    let scaled = (value as f64 * scale).round();
    if scaled < 1.0 { 1 } else { scaled as i32 }
}

fn scale_metrics(metrics: &FrameMetrics, scale: f64) -> FrameMetrics {
    if scale >= 0.999 {
        return *metrics;
    }
    let mut scaled = FrameMetrics {
        dpi: metrics.dpi,
        outer_h: scale_len(metrics.outer_h, scale),
        capsule_h: scale_len(metrics.capsule_h, scale),
        pad_x: scale_len(metrics.pad_x, scale),
        gap: scale_len(metrics.gap, scale),
        inset: scale_len(metrics.inset, scale),
        shadow_pad: scale_len(metrics.shadow_pad, scale),
        shadow_dy: scale_len(metrics.shadow_dy, scale),
        blur: scale_len(metrics.blur, scale),
        rise: scale_len(metrics.rise, scale),
        hairline: metrics.hairline.max(1),
        font_px: ((metrics.font_px as f64) * scale).max(1.0) as f32,
    };
    if scaled.capsule_h > scaled.outer_h {
        scaled.capsule_h = scaled.outer_h;
    }
    scaled
}

fn fit_scale(win_w: i32, win_h: i32, fit_w: i32, fit_h: i32) -> f64 {
    if win_w <= 0 || win_h <= 0 || fit_w <= 0 || fit_h <= 0 {
        return 1.0;
    }
    if win_w <= fit_w && win_h <= fit_h {
        return 1.0;
    }
    let sx = fit_w as f64 / win_w as f64;
    let sy = fit_h as f64 / win_h as f64;
    sx.min(sy).clamp(0.05, 1.0)
}

fn layout_body(text_widths: &[i32], metrics: &FrameMetrics) -> BodyLayout {
    let mut x = metrics.inset;
    let mut segs = Vec::with_capacity(text_widths.len());
    for (index, width) in text_widths.iter().copied().enumerate() {
        let w = width.max(0).saturating_add(metrics.pad_x.saturating_mul(2));
        if index > 0 {
            x = x.saturating_add(metrics.gap);
        }
        segs.push(Seg { index, x, w });
        x = x.saturating_add(w);
    }
    let body_w = if text_widths.is_empty() {
        0
    } else {
        x.saturating_add(metrics.inset)
    };
    let capsule_h = metrics.capsule_h.min(metrics.outer_h.max(0));
    BodyLayout {
        body_w,
        body_h: metrics.outer_h,
        capsule_y: (metrics.outer_h - capsule_h) / 2,
        capsule_h,
        segs,
    }
}

fn capsule_target(layout: &BodyLayout, active: usize, pad: i32) -> (f64, f64) {
    let Some(seg) = layout.segs.get(active) else {
        return (0.0, 0.0);
    };
    ((pad + seg.x) as f64, seg.w as f64)
}

fn hit_ranges(body_x: i32, body_y: i32, body: &BodyLayout, _gap: i32) -> (Rect, Vec<HitSeg>) {
    let pill = Rect {
        x: body_x,
        y: body_y,
        w: body.body_w,
        h: body.body_h,
    };
    let n = body.segs.len();
    let mut segs = Vec::with_capacity(n);
    for (i, seg) in body.segs.iter().enumerate() {
        let x0 = if i == 0 {
            body_x
        } else {
            let prev = &body.segs[i - 1];
            let gap_start = body_x + prev.x + prev.w;
            let gap_end = body_x + seg.x;
            gap_start + (gap_end - gap_start) / 2
        };
        let x1 = if i + 1 == n {
            body_x + body.body_w
        } else {
            let next = &body.segs[i + 1];
            let gap_start = body_x + seg.x + seg.w;
            let gap_end = body_x + next.x;
            gap_start + (gap_end - gap_start) / 2
        };
        segs.push(HitSeg {
            index: seg.index,
            x0,
            x1,
        });
    }
    (pill, segs)
}

fn eases_position(distance: f64, dpi: u32) -> bool {
    distance < pill_geom::px(80, dpi) as f64
}

fn anchor_center(anchor: Rect, cursor: bool) -> (f64, f64) {
    if cursor {
        (anchor.x as f64, anchor.y as f64)
    } else {
        (
            anchor.x as f64 + anchor.w as f64 / 2.0,
            anchor.y as f64 + anchor.h as f64 / 2.0,
        )
    }
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

fn aim(travel: &mut Travel, now: u64, to: f64, duration_ms: u64, snap: bool) {
    if snap {
        *travel = Travel::snap(to, now);
        return;
    }
    if (travel.to - to).abs() < 0.01 {
        return;
    }
    travel.retarget(now, to, duration_ms);
}

fn shadow_alpha(mask: u8) -> u8 {
    (((mask as u32) * 51 + 127) / 255) as u8
}

fn center_inside(px: f64, py: f64, x: f64, y: f64, w: f64, h: f64) -> bool {
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    let radius = h * 0.5;
    let cy = y + radius;
    let left = x + radius;
    let right = x + w - radius;
    let dx = if right < left {
        px - (x + w * 0.5)
    } else if px < left {
        px - left
    } else if px > right {
        px - right
    } else {
        0.0
    };
    let dy = py - cy;
    dx * dx + dy * dy <= radius * radius
}

fn build_mask(w: i32, h: i32, x: i32, y: i32, pw: i32, ph: i32) -> Vec<u8> {
    let mut mask = vec![0u8; (w as usize) * (h as usize)];
    for py in 0..h {
        for px in 0..w {
            if center_inside(px as f64 + 0.5, py as f64 + 0.5, x as f64, y as f64, pw as f64, ph as f64) {
                mask[(py * w + px) as usize] = 255;
            }
        }
    }
    mask
}

fn shift_rows(buf: &mut [u8], stride: usize, height: usize, dy: usize) {
    if dy == 0 || stride == 0 || height == 0 {
        return;
    }
    let bytes = stride.saturating_mul(height);
    if buf.len() < bytes {
        return;
    }
    if dy >= height {
        buf[..bytes].fill(0);
        return;
    }
    let shift = stride * dy;
    buf.copy_within(0..bytes - shift, shift);
    buf[..shift].fill(0);
}

fn box_h(src: &[u8], dst: &mut [u8], w: i32, h: i32, r: i32) {
    let denom = r * 2 + 1;
    for y in 0..h {
        let mut sum = 0i32;
        for k in -r..=r {
            let sx = k.clamp(0, w - 1);
            sum += src[(y * w + sx) as usize] as i32;
        }
        for x in 0..w {
            dst[(y * w + x) as usize] = (sum / denom) as u8;
            let remove_x = (x - r).clamp(0, w - 1);
            let add_x = (x + r + 1).clamp(0, w - 1);
            sum += src[(y * w + add_x) as usize] as i32;
            sum -= src[(y * w + remove_x) as usize] as i32;
        }
    }
}

fn box_v(src: &[u8], dst: &mut [u8], w: i32, h: i32, r: i32) {
    let denom = r * 2 + 1;
    for x in 0..w {
        let mut sum = 0i32;
        for k in -r..=r {
            let sy = k.clamp(0, h - 1);
            sum += src[(sy * w + x) as usize] as i32;
        }
        for y in 0..h {
            dst[(y * w + x) as usize] = (sum / denom) as u8;
            let remove_y = (y - r).clamp(0, h - 1);
            let add_y = (y + r + 1).clamp(0, h - 1);
            sum += src[(add_y * w + x) as usize] as i32;
            sum -= src[(remove_y * w + x) as usize] as i32;
        }
    }
}

fn blur_mask(mask: &mut [u8], w: i32, h: i32, radius: i32) {
    if radius <= 0 || w <= 0 || h <= 0 || mask.len() < (w as usize) * (h as usize) {
        return;
    }
    let mut horizontal = vec![0u8; mask.len()];
    let mut current = mask.to_vec();
    for _ in 0..3 {
        box_h(&current, &mut horizontal, w, h, radius);
        box_v(&horizontal, &mut current, w, h, radius);
    }
    mask.copy_from_slice(&current);
}

fn shadow_bitmap(w: i32, h: i32, x: i32, y: i32, layout: &BodyLayout, metrics: &FrameMetrics) -> Vec<u8> {
    let mut mask = build_mask(w, h, x, y, layout.body_w, layout.body_h);
    shift_rows(&mut mask, w as usize, h as usize, metrics.shadow_dy.max(0) as usize);
    blur_mask(&mut mask, w, h, metrics.blur);
    let mut out = vec![0u8; mask.len() * 4];
    for (i, sample) in mask.iter().enumerate() {
        out[i * 4 + 3] = shadow_alpha(*sample);
    }
    out
}

fn scale_premul(buf: &mut [u8], opacity: f64) {
    if opacity >= 1.0 {
        return;
    }
    if opacity <= 0.0 {
        buf.fill(0);
        return;
    }
    for channel in buf.iter_mut() {
        *channel = ((*channel as f64) * opacity).round().clamp(0.0, 255.0) as u8;
    }
}

fn composite_over(dst: &mut [u8], src: &[u8]) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    while i + 3 < n {
        let inv = 255 - src[i + 3] as u32;
        for c in 0..4 {
            let mixed = src[i + c] as u32 + (dst[i + c] as u32 * inv + 127) / 255;
            dst[i + c] = mixed.min(255) as u8;
        }
        i += 4;
    }
}

fn d2d_color(rgb: (u8, u8, u8), alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: rgb.0 as f32 / 255.0,
        g: rgb.1 as f32 / 255.0,
        b: rgb.2 as f32 / 255.0,
        a: alpha,
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

fn solid_brush(target: &ID2D1RenderTarget, color: &D2D1_COLOR_F) -> Option<ID2D1Brush> {
    let brush = unsafe { target.CreateSolidColorBrush(color, None).ok()? };
    brush.cast().ok()
}

unsafe fn paint_frame(
    target: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    format: &IDWriteTextFormat,
    metrics: &FrameMetrics,
    layout: &BodyLayout,
    labels: &[PillLabel],
    accent: (u8, u8, u8),
    letters_black: bool,
    cap_x: f32,
    cap_w: f32,
) -> bool {
    unsafe {
        let pad = metrics.shadow_pad as f32;
        let body_w = layout.body_w as f32;
        let body_h = layout.body_h as f32;
        let fill = d2d_color(FILL, 1.0);
        let Some(fill_brush) = solid_brush(target, &fill) else {
            return false;
        };
        let pill = rounded(pad, pad, body_w, body_h, body_h * 0.5);
        target.FillRoundedRectangle(&pill, &fill_brush);
        let hair = metrics.hairline as f32;
        if hair >= 1.0 {
            let inset = hair * 0.5;
            let radius = body_h * 0.5 - inset;
            if radius > 0.0 && body_w > hair && body_h > hair {
                let stroke = d2d_color((0, 0, 0), HAIRLINE_ALPHA);
                if let Some(stroke_brush) = solid_brush(target, &stroke) {
                    let edge = rounded(pad + inset, pad + inset, body_w - hair, body_h - hair, radius);
                    target.DrawRoundedRectangle(&edge, &stroke_brush, hair, None::<&ID2D1StrokeStyle>);
                }
            }
        }
        let cap_y = pad + layout.capsule_y as f32;
        let cap_h = layout.capsule_h as f32;
        if cap_w > 0.0 && cap_h > 0.0 {
            let accent_color = d2d_color(accent, 1.0);
            if let Some(accent_brush) = solid_brush(target, &accent_color) {
                let capsule = rounded(cap_x, cap_y, cap_w, cap_h, cap_h * 0.5);
                target.FillRoundedRectangle(&capsule, &accent_brush);
            }
        }
        let gray = d2d_color(INACTIVE, 1.0);
        let Some(gray_brush) = solid_brush(target, &gray) else {
            return false;
        };
        draw_labels(target, format, layout, labels, metrics, &gray_brush, cap_x, cap_w, false);
        let letters = if letters_black { (0, 0, 0) } else { (255, 255, 255) };
        let letter_color = d2d_color(letters, 1.0);
        if let Some(letter_brush) = solid_brush(target, &letter_color) {
            draw_contrast_clipped(
                target,
                factory,
                format,
                layout,
                labels,
                metrics,
                &letter_brush,
                cap_x,
                cap_y,
                cap_w,
                cap_h,
            );
        }
        true
    }
}

unsafe fn draw_labels(
    target: &ID2D1RenderTarget,
    format: &IDWriteTextFormat,
    layout: &BodyLayout,
    labels: &[PillLabel],
    metrics: &FrameMetrics,
    brush: &ID2D1Brush,
    cap_x: f32,
    cap_w: f32,
    only_overlap: bool,
) {
    unsafe {
        let pad = metrics.shadow_pad as f32;
        let top = pad;
        let bottom = pad + layout.body_h as f32;
        for (seg, label) in layout.segs.iter().zip(labels.iter()) {
            let left = pad + seg.x as f32;
            let right = left + seg.w as f32;
            if only_overlap && (right <= cap_x || left >= cap_x + cap_w) {
                continue;
            }
            if label.text.is_empty() {
                continue;
            }
            let wide: Vec<u16> = label.text.encode_utf16().collect();
            let rect = D2D_RECT_F { left, top, right, bottom };
            target.DrawText(
                &wide,
                format,
                &rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

unsafe fn draw_contrast_clipped(
    target: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    format: &IDWriteTextFormat,
    layout: &BodyLayout,
    labels: &[PillLabel],
    metrics: &FrameMetrics,
    brush: &ID2D1Brush,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    unsafe {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let shape = rounded(x, y, w, h, h * 0.5);
        if let Ok(rounded_geometry) = factory.CreateRoundedRectangleGeometry(&shape) {
            if let Ok(geometry) = rounded_geometry.cast::<ID2D1Geometry>() {
                if let Ok(layer) = target.CreateLayer(None) {
                    let mut params = D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: 16384.0,
                            bottom: 16384.0,
                        },
                        geometricMask: ManuallyDrop::new(Some(geometry)),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: std::mem::zeroed(),
                        opacity: 1.0,
                        opacityBrush: ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS_NONE,
                    };
                    set_identity_mask(&mut params);
                    target.PushLayer(&params, &layer);
                    draw_labels(target, format, layout, labels, metrics, brush, x, w, true);
                    target.PopLayer();
                    let _mask = ManuallyDrop::into_inner(params.geometricMask);
                    let _brush = ManuallyDrop::into_inner(params.opacityBrush);
                    return;
                }
            }
        }
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        target.PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        draw_labels(target, format, layout, labels, metrics, brush, x, w, true);
        target.PopAxisAlignedClip();
    }
}

fn set_identity_mask(params: &mut D2D1_LAYER_PARAMETERS) {
    let ptr = &mut params.maskTransform as *mut _ as *mut f32;
    unsafe {
        *ptr = 1.0;
        *ptr.add(1) = 0.0;
        *ptr.add(2) = 0.0;
        *ptr.add(3) = 1.0;
        *ptr.add(4) = 0.0;
        *ptr.add(5) = 0.0;
    }
}

fn create_wic_target(
    d2d: &ID2D1Factory,
    bitmap: &windows::Win32::Graphics::Imaging::IWICBitmap,
) -> Option<ID2D1RenderTarget> {
    let kinds = [
        D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        D2D1_RENDER_TARGET_TYPE_DEFAULT,
    ];
    for kind in kinds {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: kind,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        if let Ok(target) = unsafe { d2d.CreateWicBitmapRenderTarget(bitmap, &props) } {
            unsafe { target.SetDpi(96.0, 96.0) };
            return Some(target);
        }
    }
    None
}

fn measure_text(dwrite: &IDWriteFactory, format: &IDWriteTextFormat, text: &str) -> Option<i32> {
    if text.is_empty() {
        return Some(0);
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let layout = unsafe { dwrite.CreateTextLayout(&wide, format, 100000.0, 100000.0).ok()? };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics).ok()? };
    if !metrics.width.is_finite() || metrics.width < 0.0 {
        Some(0)
    } else {
        Some(metrics.width.ceil() as i32)
    }
}

fn choose_weight(factory: &IDWriteFactory) -> Option<DWRITE_FONT_WEIGHT> {
    unsafe {
        let mut collection: Option<IDWriteFontCollection> = None;
        factory.GetSystemFontCollection(&mut collection, false).ok()?;
        let collection = collection?;
        let mut index = 0u32;
        let mut exists = BOOL(0);
        collection.FindFamilyName(w!("Segoe UI"), &mut index, &mut exists).ok()?;
        if !exists.as_bool() {
            return None;
        }
        let family = collection.GetFontFamily(index).ok()?;
        if let Ok(font) = family.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        ) {
            if font.GetWeight() == DWRITE_FONT_WEIGHT_SEMI_BOLD {
                return Some(DWRITE_FONT_WEIGHT_SEMI_BOLD);
            }
        }
        if let Ok(font) = family.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        ) {
            if font.GetWeight() == DWRITE_FONT_WEIGHT_BOLD {
                return Some(DWRITE_FONT_WEIGHT_BOLD);
            }
        }
        None
    }
}

fn monitor_work(anchor: Rect, cursor: bool) -> (u32, Rect) {
    let point = if cursor {
        POINT { x: anchor.x, y: anchor.y }
    } else {
        POINT {
            x: anchor.x.saturating_add(anchor.w / 2),
            y: anchor.y.saturating_add(anchor.h / 2),
        }
    };
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let dpi = dpi_of(monitor);
        let margin = pill_geom::px(4, dpi);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if monitor.is_invalid() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return (
                dpi,
                Rect { x: point.x - 2000, y: point.y - 1200, w: 4000, h: 2400 },
            );
        }
        let work = info.rcWork;
        (
            dpi,
            Rect {
                x: work.left.saturating_add(margin),
                y: work.top.saturating_add(margin),
                w: work.right.saturating_sub(work.left).saturating_sub(margin.saturating_mul(2)).max(0),
                h: work.bottom.saturating_sub(work.top).saturating_sub(margin.saturating_mul(2)).max(0),
            },
        )
    }
}

fn dpi_of(monitor: HMONITOR) -> u32 {
    if monitor.is_invalid() {
        return 96;
    }
    let mut x = 0u32;
    let mut y = 0u32;
    unsafe {
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() || x == 0 {
            96
        } else {
            x
        }
    }
}

fn create_dib(w: i32, h: i32) -> Option<Dib> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let byte_count = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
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
        Some(Dib { w, h, bitmap, bits: bits as *mut u8 })
    }
}

unsafe fn layered_update(hwnd: HWND, bitmap: HBITMAP, w: i32, h: i32, x: i32, y: i32) -> bool {
    unsafe {
        if hwnd.0.is_null() || bitmap.is_invalid() {
            return false;
        }
        let screen = GetDC(None);
        if screen.is_invalid() {
            return false;
        }
        let mem = CreateCompatibleDC(Some(screen));
        if mem.is_invalid() {
            let _ = ReleaseDC(None, screen);
            return false;
        }
        let old = SelectObject(mem, HGDIOBJ::from(bitmap));
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dst = POINT { x, y };
        let src = POINT { x: 0, y: 0 };
        let size = windows::Win32::Foundation::SIZE { cx: w, cy: h };
        let ok = UpdateLayeredWindow(
            hwnd,
            Some(screen),
            Some(&dst),
            Some(&size),
            Some(mem),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .is_ok();
        if !old.is_invalid() {
            SelectObject(mem, old);
        }
        let _ = DeleteDC(mem);
        let _ = ReleaseDC(None, screen);
        ok
    }
}

fn pill_hwnd() -> HWND {
    HWND(PILL_HWND.load(Ordering::Acquire))
}

fn show_window() {
    let hwnd = pill_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub(crate) fn ticks() -> u64 {
    unsafe { GetTickCount64() }
}

fn with_presenter<R>(f: impl FnOnce(&mut Presenter) -> R) -> Option<R> {
    let ptr = PRESENTER.load(Ordering::Acquire) as *mut Presenter;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { f(&mut *ptr) })
    }
}

// Update hit metadata only when Windows actually displays these pixels.
fn submit_frame(snap: HitSnap, present: impl FnOnce() -> bool, publish: impl FnOnce(HitSnap)) -> bool {
    if !present() {
        return false;
    }
    publish(snap);
    true
}

fn publish_hit(snap: HitSnap) {
    let new = Box::into_raw(Box::new(snap));
    let old = HIT.swap(new, Ordering::AcqRel);
    if !old.is_null() {
        unsafe { drop(Box::from_raw(old)) };
    }
}

fn free_hit() {
    let old = HIT.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !old.is_null() {
        unsafe { drop(Box::from_raw(old)) };
    }
}

fn hit_snapshot() -> Option<HitSnap> {
    let ptr = HIT.load(Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { (*ptr).clone() })
    }
}

fn publish_accent(rgb: (u8, u8, u8)) {
    let packed = ((rgb.0 as u32) << 16) | ((rgb.1 as u32) << 8) | rgb.2 as u32;
    ACCENT_PACKED.store(packed, Ordering::Release);
    ACCENT_READY.store(true, Ordering::Release);
}

fn unpack_accent(packed: u32) -> (u8, u8, u8) {
    (
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        (packed & 0xFF) as u8,
    )
}

fn read_accent_sources(settings: Option<&UISettings>) -> (u8, u8, u8) {
    if let Some(settings) = settings {
        if let Ok(color) = settings.GetColorValue(UIColorType::Accent) {
            return (color.R, color.G, color.B);
        }
    }
    if let Some(rgb) = read_registry_accent() {
        (rgb.r, rgb.g, rgb.b)
    } else {
        (0x00, 0x78, 0xD4)
    }
}

fn read_registry_accent() -> Option<accent::Rgb> {
    unsafe {
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        );
        if status != ERROR_SUCCESS || size < 4 {
            return None;
        }
        Some(accent::rgb_from_aabbggrr(value))
    }
}

fn post_accent() {
    let raw = crate::tray::TRAY_HWND.load(Ordering::Acquire);
    if raw.is_null() {
        return;
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(raw)), WM_APP_ACCENT, WPARAM(0), LPARAM(0));
    }
}

fn signed_point(lparam: LPARAM) -> (i32, i32) {
    let packed = lparam.0 as u32;
    let x = packed as u16 as i16 as i32;
    let y = (packed >> 16) as u16 as i16 as i32;
    (x, y)
}

fn nchit(screen_x: i32, screen_y: i32) -> LRESULT {
    let Some(snap) = hit_snapshot() else {
        return LRESULT(HTTRANSPARENT as isize);
    };
    let x = screen_x - snap.origin_x;
    let y = screen_y - snap.origin_y;
    if snap.segment_for(switch_layout::active_owner(), x, y).is_some() {
        LRESULT(HTCLIENT as isize)
    } else {
        LRESULT(HTTRANSPARENT as isize)
    }
}

fn on_primary_click(x: i32, y: i32) {
    cancel_interaction();
    let Some(snap) = hit_snapshot() else {
        return;
    };
    let current = switch_layout::active_owner();
    if let Some((owner, hkl)) = snap.switch_for(current, x, y) {
        switch_layout::request(owner, hkl); // Existing single-click behavior.
    } else if let Some(slide) = Slide::begin(&snap, current, x, y) {
        let hwnd = pill_hwnd();
        if hwnd.0.is_null() { return; }
        unsafe { SetCapture(hwnd); }
        if unsafe { GetCapture() } != hwnd { return; }
        let mut track = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        if unsafe { TrackMouseEvent(&mut track) }.is_err() { release_local_capture(); return; }
        DRAG.with(|slot| *slot.borrow_mut() = Some(slide));
    }
}

unsafe fn register_pill_class(instance: HINSTANCE) -> bool {
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR(std::ptr::null_mut()));
        let class = WNDCLASSW {
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(pill_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON::default(),
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: w!("LngPill"),
        };
        RegisterClassW(&class) != 0
    }
}

unsafe extern "system" fn pill_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCHITTEST {
        let (x, y) = signed_point(lparam);
        return nchit(x, y);
    }
    if msg == WM_LBUTTONDOWN {
        let (x, y) = signed_point(lparam);
        on_primary_click(x, y);
        return LRESULT(0);
    }
    if msg == WM_MOUSEMOVE {
        let (x, y) = signed_point(lparam);
        motion(x, y, wparam.0 & 1 != 0);
        return LRESULT(0);
    }
    if msg == WM_LBUTTONUP {
        let (x, y) = signed_point(lparam);
        finish_slide(x, y);
        return LRESULT(0);
    }
    if msg == WM_PREVIEW {
        let _ = with_presenter(|p| { if p.on_screen && !p.hiding { let _ = p.redraw(ticks()); } });
        return LRESULT(0);
    }
    if msg == WM_CANCELMODE || msg == WM_CAPTURECHANGED || msg == WM_MOUSELEAVE_LOCAL
        || (msg == WM_ENABLE && wparam.0 == 0) || (msg == WM_SHOWWINDOW && wparam.0 == 0)
        || (msg == WM_KEYDOWN && wparam.0 == 0x1b)
    {
        cancel_interaction();
    }
    if msg == WM_LBUTTONDBLCLK {
        return LRESULT(0);
    }
    if msg == WM_SETCURSOR {
        let hit = (lparam.0 as u32) & 0xFFFF;
        if hit == HTCLIENT {
            unsafe {
                let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR(std::ptr::null_mut()));
                let _ = SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
    }
    if msg == WM_DPICHANGED || msg == WM_DISPLAYCHANGE {
        cancel_interaction();
        on_display_change();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_use_px_and_keep_hairline_when_shrunk() {
        let metrics = frame_metrics(96);
        assert_eq!(metrics.outer_h, 32);
        assert_eq!(metrics.capsule_h, 26);
        assert_eq!(metrics.pad_x, 10);
        assert_eq!(metrics.gap, 6);
        assert_eq!(metrics.inset, 3);
        assert_eq!(metrics.shadow_pad, 16);
        assert_eq!(metrics.shadow_dy, 2);
        assert_eq!(metrics.blur, 8);
        assert_eq!(metrics.rise, 4);
        assert_eq!(metrics.hairline, 1);
        assert_eq!(metrics.font_px, 12.0);
        let hi = frame_metrics(144);
        assert_eq!(hi.outer_h, pill_geom::px(32, 144));
        assert_eq!(hi.hairline, pill_geom::px(1, 144).max(1));
        let scaled = scale_metrics(&hi, 0.5);
        assert_eq!(scaled.hairline, hi.hairline);
        assert!(scaled.outer_h < hi.outer_h);
    }

    #[test]
    fn segment_gaps_split_and_caps_belong_to_the_ends() {
        let metrics = frame_metrics(96);
        let body = layout_body(&[20, 20], &metrics);
        assert_eq!(body.body_w, 92);
        assert_eq!(body.body_h, 32);
        assert_eq!(body.segs[0].x, 3);
        assert_eq!(body.segs[0].w, 40);
        assert_eq!(body.segs[1].x, 49);
        let (pill, hits) = hit_ranges(12, 12, &body, metrics.gap);
        assert_eq!(hits[0].x0, 12);
        assert_eq!(hits[0].x1, 58);
        assert_eq!(hits[1].x0, 58);
        assert_eq!(hits[1].x1, 104);
        assert_eq!(pill_geom::hit_segment(0, 20, pill, &hits), None);
        assert_eq!(pill_geom::hit_segment(20, 28, pill, &hits), Some(0));
        assert_eq!(pill_geom::hit_segment(70, 28, pill, &hits), Some(1));
        assert_eq!(pill_geom::hit_segment(14, 28, pill, &hits), Some(0));
    }

    #[test]
    fn slide_previews_without_committing_and_only_finishes_over_a_verified_destination() {
        let a = FocusOwner { hwnd: 8, epoch: 3 };
        let metrics = frame_metrics(96);
        let body = layout_body(&[20, 20, 20], &metrics);
        let (pill, segs) = hit_ranges(12, 12, &body, metrics.gap);
        let frame = HitSnap { owner: a, origin_x: 200, origin_y: 300, pill, segs, active: 0,
            request_hkls: vec![Some(10), Some(20), None] };
        let begin = || Slide::begin(&frame, Some(a), 30, 28).unwrap();
        assert!(Slide::begin(&frame, Some(a), 70, 28).is_none()); // ordinary inactive click
        assert_eq!(frame.switch_for(Some(a), 70, 28), Some((a, 20)));
        assert!(frame.switch_for(Some(a), 30, 28).is_none());
        let mut gesture = begin();
        gesture.preview = gesture.destination(&frame, Some(a), 70, 28);
        assert_eq!(gesture.preview, Some(1));
        assert_eq!(frame.active, 0); // untouched until button-up
        assert_eq!(gesture.finish(&frame, Some(a), 70, 28), Some((a, 20)));
        assert!(begin().finish(&frame, Some(a), 30, 28).is_none()); // click on active
        assert!(begin().finish(&frame, Some(a), -3, 28).is_none());
        assert!(begin().finish(&frame, Some(a), 125, 28).is_none()); // display-only
        assert!(begin().finish(&frame, None, 70, 28).is_none()); // hide/lost focus
        assert!(begin().finish(&frame, Some(FocusOwner { epoch: 4, ..a }), 70, 28).is_none());
        for changed in [
            HitSnap { origin_x: 201, ..frame.clone() },
            HitSnap { active: 1, ..frame.clone() },
            HitSnap { request_hkls: vec![Some(10), Some(30), None], ..frame.clone() }
        ] { assert!(begin().finish(&changed, Some(a), 70, 28).is_none()); }
        let unknown = HitSnap { active: 2, ..frame };
        assert!(Slide::begin(&unknown, Some(a), 125, 28).is_none());
    }

    #[test]
    fn failed_rerender_keeps_old_pixels_inert_for_the_new_focus() {
        let a = FocusOwner { hwnd: 10, epoch: 1 };
        let b = FocusOwner { hwnd: 20, epoch: 2 };
        let reused_a = FocusOwner { hwnd: 10, epoch: 3 };
        let metrics = frame_metrics(96);
        let layout = layout_body(&[20, 20, 20], &metrics);
        let frame = |owner| {
            let (pill, segs) = hit_ranges(12, 12, &layout, metrics.gap);
            HitSnap {
                owner,
                origin_x: 0,
                origin_y: 0,
                pill,
                segs,
                active: 0,
                request_hkls: vec![Some(0x0409), Some(0x0419), None],
            }
        };
        let mut visible = None;
        assert!(submit_frame(frame(a), || true, |snap| visible = Some(snap)));
        assert!(!submit_frame(frame(b), || false, |snap| visible = Some(snap)));

        let stale = visible.as_ref().unwrap();
        assert_eq!(stale.switch_for(Some(a), 70, 28), Some((a, 0x0419)));
        for next in [Some(b), Some(reused_a), None] {
            assert_eq!(stale.segment_for(next, 70, 28), None);
            assert_eq!(stale.switch_for(next, 70, 28), None);
        }

        assert!(submit_frame(frame(b), || true, |snap| visible = Some(snap)));
        let current = visible.unwrap();
        assert_eq!(current.switch_for(Some(b), 70, 28), Some((b, 0x0419)));
        assert_eq!(current.segment_for(Some(b), 110, 28), Some(2));
        assert_eq!(current.switch_for(Some(b), 110, 28), None);
    }

    #[test]
    fn travel_follows_ease_out_cubic_and_retargets_from_now() {
        assert_eq!(SHOW_MS, 140);
        assert_eq!(HIDE_MS, 100);
        assert_eq!(MOVE_MS, 160);
        let travel = Travel::new(10.0, 18.0, 1_000, MOVE_MS);
        assert_eq!(travel.sample(1_000), 10.0);
        let mid = travel.sample(1_080);
        let expected = 10.0 + 8.0 * pill_geom::ease_out_cubic(0.5);
        assert!((mid - expected).abs() < 1e-9);
        assert_eq!(travel.sample(1_160), 18.0);
        let mut fading = Travel::new(0.0, 1.0, 0, SHOW_MS);
        let at = fading.sample(70);
        fading.retarget(70, 0.0, HIDE_MS);
        assert!((fading.sample(70) - at).abs() < 1e-9);
        assert!((at - pill_geom::ease_out_cubic(0.5)).abs() < 1e-9);
    }

    #[test]
    fn position_eases_only_inside_the_scaled_threshold() {
        assert!(eases_position(79.0, 96));
        assert!(!eases_position(80.0, 96));
        assert_eq!(pill_geom::px(80, 144), 120);
        assert!(eases_position(119.0, 144));
        assert!(!eases_position(120.0, 144));
        assert_eq!(fit_scale(200, 80, 100, 100), 0.5);
        assert_eq!(fit_scale(40, 20, 100, 100), 1.0);
    }

    #[test]
    fn shadow_composite_and_opacity_are_premultiplied() {
        assert_eq!(shadow_alpha(0), 0);
        assert_eq!(shadow_alpha(255), 51);
        assert_eq!(FILL, (0xF4, 0xF4, 0xF5));
        assert_eq!(INACTIVE, (0x6B, 0x6B, 0x70));
        let mut dst = [0u8, 0, 0, 51, 9, 8, 7, 6];
        composite_over(&mut dst, &[255, 255, 255, 255, 0, 0, 0, 0]);
        assert_eq!(&dst[0..4], &[255, 255, 255, 255]);
        assert_eq!(&dst[4..8], &[9, 8, 7, 6]);
        let mut px = [10u8, 20, 30, 40];
        scale_premul(&mut px, 0.5);
        assert_eq!(px, [5, 10, 15, 20]);
        let mut rows = [1u8, 1, 1, 1, 2, 2, 2, 2];
        shift_rows(&mut rows, 4, 2, 1);
        assert_eq!(rows, [0, 0, 0, 0, 1, 1, 1, 1]);
    }

    #[test]
    fn three_pass_box_blur_matches_a_clamped_kernel() {
        let mut mask = vec![0u8, 255, 0];
        blur_mask(&mut mask, 3, 1, 1);
        assert_eq!(mask, slow_blur3(&[0, 255, 0], 3, 1, 1));
        let solid = vec![200u8; 25];
        let mut blurred = solid.clone();
        blur_mask(&mut blurred, 5, 5, 1);
        assert_eq!(blurred, solid);
    }

    fn slow_blur3(src: &[u8], w: i32, h: i32, r: i32) -> Vec<u8> {
        let mut cur = src.to_vec();
        let denom = (r * 2 + 1) as i32;
        for _ in 0..3 {
            let mut horizontal = vec![0u8; cur.len()];
            for y in 0..h {
                for x in 0..w {
                    let mut sum = 0i32;
                    for k in -r..=r {
                        let sx = (x + k).clamp(0, w - 1);
                        sum += cur[(y * w + sx) as usize] as i32;
                    }
                    horizontal[(y * w + x) as usize] = (sum / denom) as u8;
                }
            }
            let mut vertical = vec![0u8; cur.len()];
            for x in 0..w {
                for y in 0..h {
                    let mut sum = 0i32;
                    for k in -r..=r {
                        let sy = (y + k).clamp(0, h - 1);
                        sum += horizontal[(sy * w + x) as usize] as i32;
                    }
                    vertical[(y * w + x) as usize] = (sum / denom) as u8;
                }
            }
            cur = vertical;
        }
        cur
    }
}
