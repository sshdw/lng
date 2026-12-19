//! Direct2D pill. The WinEvent hook, UI Automation, and TSF are not installed here.

#![allow(dead_code)]

use std::ffi::c_void;
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TRACKMOUSEEVENT, TME_LEAVE, VIRTUAL_KEY, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetMessageTime, GetSystemMetrics, PeekMessageW, MSG, PM_NOREMOVE, SM_SWAPBUTTON, WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONUP, WM_MOUSEMOVE, WM_ENABLE, WM_KEYDOWN, WM_SHOWWINDOW, WM_TIMER, WM_SETTINGCHANGE, SPI_SETMOUSEBUTTONSWAP};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO};
use windows::Win32::System::Threading::GetCurrentThreadId;
use crate::edit_guard::{self, CueAdmit, CueGate, CueGeometry, CueRequest, CueState};
use crate::glass::{Lens,Motion,Palette};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{w, BOOL, IInspectable, IUnknown, Interface};
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{
    COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Brush, ID2D1Factory, ID2D1RenderTarget,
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
    CreateWindowExW, DefWindowProcW, IsWindow, KillTimer, LoadCursorW, PostMessageW, RegisterClassW,
    SetCursor, SetTimer, ShowWindow, SystemParametersInfoW, UpdateLayeredWindow, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, HCURSOR, HICON, HTCLIENT, HTTRANSPARENT,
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
use crate::switch_layout::{self, FocusOwner, InputTarget};

pub const WM_APP_ACCENT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
/// Posted to the pill window (handled in `present.rs`) by
/// [`invalidate_backdrop`]. `focus_track` may call `present::invalidate_backdrop()`
/// from the WinEvent hook thread on scroll/location/foreground changes; it is
/// coalesced and safe from any thread.
pub const WM_APP_BACKDROP_DIRTY: u32 =
    windows::Win32::UI::WindowsAndMessaging::WM_APP + 8;
/// Posted by `request_edit_cue` after a verified automatic edit. Handled on
/// the pill window so the cue never activates or focuses it.
pub const WM_APP_EDIT_CUE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 9;

const WM_PREVIEW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 7;
const WM_MOUSELEAVE_LOCAL: u32 = 0x02A3;
const TIMER_DRAG: usize = 1; // pill HWND only; independent of tray timers
const TIMER_BACKDROP: usize = 2; // pill HWND only, one-shot backdrop fade/expiry wake
const TIMER_CUE: usize = 3; // pill HWND only, one-shot verified-edit cue expiry
const DRAG_POLL_MS: u32 = 16;
const DRAG_CUTOFF_MS: u64 = 12_000;
const SHOW_MS: u64 = 165;
const HIDE_MS: u64 = 115;
const SPRING_APPROACH_MS: u64 = 135;
const SPRING_RETURN_MS: u64 = 100;
const MOVE_MS: u64 = 160;
pub static PILL_HWND: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

static PRESENTER: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HIT: AtomicPtr<HitSnap> = AtomicPtr::new(std::ptr::null_mut());
static ACCENT_READY: AtomicBool = AtomicBool::new(false);
static ACCENT_PACKED: AtomicU32 = AtomicU32::new(0);
static BACKDROP_DIRTY_POSTED: AtomicBool = AtomicBool::new(false);
static CUE_POSTED: AtomicBool = AtomicBool::new(false);
static CUE_PENDING: Mutex<Option<CueRequest>> = Mutex::new(None);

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
    if let Ok(mut slot) = CUE_PENDING.lock() {
        *slot = None;
    }
    CUE_POSTED.store(false, Ordering::Release);
    let ptr = PRESENTER.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !ptr.is_null() {
        unsafe { drop(Box::from_raw(ptr as *mut Presenter)) };
    }
    free_hit();
}

pub fn set_labels(owner: FocusOwner, labels: Vec<PillLabel>, active: usize) {
    cancel_interaction();
    let _ = with_presenter(|presenter| {
        let owner_changed = presenter.labels_owner != Some(owner);
        if owner_changed {
            // A cue belongs to the exact focus owner/generation that produced
            // the verified edit; never carry it across a focus change.
            presenter.cue.clear();
            presenter.kill_cue_timer();
        } else if presenter.cue.active().is_some() {
            // Fast-path revalidation: serial, foreground root/input, live
            // target HKL and AUTO preference must still match. This clears a
            // cue as soon as the user types again, focus/layout changes or
            // AutoCorrect is disabled even if labels themselves did not move.
            let still_current = presenter
                .cue
                .active()
                .is_some_and(|c| crate::auto_edit::cue_still_valid(&c.request));
            if !still_current {
                presenter.cue.clear();
                presenter.kill_cue_timer();
            }
        }
        if !presenter.labels.iter().map(|l| &l.text).eq(labels.iter().map(|l| &l.text)) {
            presenter.glyphs.clear();
            presenter.measured.clear();
        }
        if owner_changed {
            presenter.last_side = None;
            presenter.side_flipped = false;
            if presenter.anchor_owner.is_some_and(|anchor| anchor != owner) {
                presenter.anchor_owner = None;
                presenter.pending_show = false;
            }
        }
        presenter.labels = labels;
        presenter.labels_owner = Some(owner);
        presenter.active = active;
        presenter.placed_owner = None;
        presenter.last_frame = None;
        if !presenter.labels_ready() {
            // Keep a pending show_at anchor while waiting for labels; only an
            // already visible pill needs to hide.
            if presenter.on_screen {
                presenter.begin_hide();
            }
            return;
        }
        if presenter.anchor_owner == Some(owner) {
            if presenter.on_screen {
                presenter.place_current(false, false);
            } else if presenter.pending_show {
                presenter.place_current(true, false);
            }
        }
    });
}

pub fn show_at(anchor: Rect, cursor_fallback: bool) {
    let Some(owner) = switch_layout::active_owner() else {
        return;
    };
    let _ = with_presenter(|presenter| {
        if presenter.anchor_owner != Some(owner) {
            presenter.last_side = None;
            presenter.side_flipped = false;
            presenter.cue.clear();
            presenter.kill_cue_timer();
        } else if presenter.cue.active().is_some()
            && !presenter
                .cue
                .active()
                .is_some_and(|c| crate::auto_edit::cue_still_valid(&c.request))
        {
            presenter.cue.clear();
            presenter.kill_cue_timer();
        }
        if !presenter.labels_ready() && presenter.on_screen {
            // Do not leave the previous owner's pixels visible while waiting
            // for this owner's labels.
            presenter.hide_now();
        }
        presenter.anchor = anchor;
        presenter.cursor = cursor_fallback;
        presenter.anchor_owner = Some(owner);
        if !presenter.labels_ready() {
            presenter.pending_show = true;
            return;
        }
        presenter.pending_show = false;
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
        presenter.last_frame = None;
        presenter.palette = Palette::system(rgb);
        publish_accent(presenter.palette.accent());
        if presenter.on_screen {
            let now = ticks();
            if !presenter.redraw(now) {
                presenter.hide_now();
            }
            presenter.sync_timer(now);
        }
    });
}

pub fn on_anim_frame() {
    let _ = with_presenter(|presenter| {
        if !presenter.on_screen {
            presenter.stop_timer();
            presenter.stop_backdrop_timer();
            return;
        }
        let now = ticks();
        if !presenter.redraw(now) {
            presenter.hide_now();
        }
        if presenter.hiding && presenter.opacity.arrived(now) {
            presenter.hide_now();
        }
        presenter.sync_timer(now);
    });
}

fn animations_enabled() -> bool {
    let mut enabled = BOOL(0);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION, 0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }.is_ok() && enabled.as_bool()
}

pub fn on_motion_settings_change() {
    let enabled = animations_enabled();
    let _ = with_presenter(|presenter| {
        if presenter.animate == enabled { return; }
        presenter.animate = enabled;
        if enabled { return; }
        let now = ticks();
        if presenter.hiding {
            presenter.hide_now();
        } else if presenter.on_screen {
            presenter.snap_motion(now);
            presenter.last_frame = None;
            if !presenter.redraw(now) {
                presenter.hide_now();
            }
        }
        presenter.stop_timer();
        presenter.sync_timer(now);
    });
}

/// Power/session broadcast message ids. The `windows` crate feature set used
/// by this binary does not include `Win32::System::Power` or Terminal
/// Services, so the documented raw message/wParam values are matched here.
pub const WM_POWERBROADCAST_RAW: u32 = 0x0218;
pub const WM_WTSSESSION_CHANGE_RAW: u32 = 0x02B1;

/// True when a power or terminal-session notification must discard a captured
/// backdrop: suspend/resume (lock screen, sleep, hibernate, fast startup) and
/// session lock/unlock or console/remote (dis)connect can all leave stale or
/// protected pixels in the map. Pure so it is testable without Win32 state.
pub fn session_event_invalidates(msg: u32, wparam: usize) -> bool {
    let event = wparam as u32;
    match msg {
        // PBT_APMSUSPEND, PBT_APMRESUMECRITICAL, PBT_APMRESUMESUSPEND,
        // PBT_APMRESUMEAUTOMATIC.
        WM_POWERBROADCAST_RAW => matches!(event, 0x0004 | 0x0006 | 0x0007 | 0x0012),
        // WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT,
        // WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK.
        WM_WTSSESSION_CHANGE_RAW => matches!(event, 1 | 2 | 3 | 4 | 7 | 8),
        _ => false,
    }
}

/// Drop the captured backdrop on a power/session transition and recompose
/// live material once. Bounded: it performs at most one redraw and re-arms
/// (or, with no frame left, kills) the one-shot backdrop timer.
pub fn on_power_session_change(msg: u32, wparam: usize) {
    if !session_event_invalidates(msg, wparam) {
        return;
    }
    let _ = with_presenter(|presenter| {
        let now = ticks();
        presenter.last_frame = None;
        let had = presenter.backdrop.invalidate();
        if had && presenter.on_screen && !presenter.redraw(now) {
            presenter.hide_now();
            return;
        }
        presenter.sync_backdrop_timer(now);
    });
}

pub fn on_display_change() {
    let _ = with_presenter(|presenter| {
        presenter.backdrop.invalidate();
        presenter.last_frame = None;
        let active = switch_layout::active_owner();
        let owner = presenter.anchor_owner;
        let alive = owner.is_some_and(|owner| window_alive(owner.window()));
        if display_placement_valid(
            presenter.on_screen,
            owner,
            presenter.labels_owner,
            active,
            alive,
        ) {
            presenter.place_current(false, false);
        } else {
            cancel_interaction();
            presenter.hide_now();
        }
        presenter.sync_backdrop_timer(ticks());
    });
}

/// Drop any captured backdrop and recompose live material once. Safe to call
/// from any thread (for example `focus_track`'s WinEvent hook on scroll or
/// location changes); coalesced into a posted `WM_APP_BACKDROP_DIRTY` message
/// handled on the UI thread by the pill window procedure.
pub fn invalidate_backdrop() {
    let hwnd = pill_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    if BACKDROP_DIRTY_POSTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if unsafe { PostMessageW(Some(hwnd), WM_APP_BACKDROP_DIRTY, WPARAM(0), LPARAM(0)) }.is_err() {
        BACKDROP_DIRTY_POSTED.store(false, Ordering::Release);
    }
}

fn on_backdrop_dirty() {
    BACKDROP_DIRTY_POSTED.store(false, Ordering::Release);
    let _ = with_presenter(|presenter| {
        let now = ticks();
        let had = presenter.backdrop.invalidate();
        if had {
            presenter.last_frame = None;
            if presenter.on_screen && !presenter.redraw(now) {
                presenter.hide_now();
            }
        }
        presenter.sync_backdrop_timer(now);
    });
}

fn on_backdrop_tick() {
    let _ = with_presenter(|presenter| {
        let now = ticks();
        presenter.kill_backdrop_timer();
        if !presenter.on_screen {
            presenter.backdrop.clear();
            return;
        }
        if presenter.backdrop.expire(now) {
            // Column expiry, fade-strength change, or whole-frame expiry.
            presenter.last_frame = None;
            if !presenter.redraw(now) {
                // Never leave expired pixels frozen on screen.
                presenter.hide_now();
                return;
            }
        }
        presenter.sync_backdrop_timer(now);
    });
}

/// Queue a verified automatic-edit cue and wake the pill window. Only called
/// after text readback and actual layout confirmation both succeeded for an
/// automatic edit. Overwrites any not-yet-handled request; never activates
/// the pill or changes focus.
pub(crate) fn request_edit_cue(req: CueRequest) {
    let hwnd = pill_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    let Ok(mut slot) = CUE_PENDING.lock() else {
        return;
    };
    *slot = Some(req);
    drop(slot);
    if CUE_POSTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if unsafe { PostMessageW(Some(hwnd), WM_APP_EDIT_CUE, WPARAM(0), LPARAM(0)) }.is_err() {
        CUE_POSTED.store(false, Ordering::Release);
    }
}

/// Remove any visible verified-edit cue and restore the normal pill layout.
/// Used for manual layout switches and when AutoCorrect is disabled.
pub(crate) fn clear_edit_cue() {
    let _ = with_presenter(|p| {
        if p.cue.clear().changed {
            p.kill_cue_timer();
            p.glyphs.clear();
            p.last_frame = None;
            if p.on_screen && !p.hiding && p.placed_owner.is_some() {
                let now = ticks();
                p.place_current(false, false);
                p.sync_cue_timer(now);
            }
        }
    });
}

fn on_edit_cue_request(req: CueRequest) {
    let _ = with_presenter(|p| {
        let now = ticks();
        let owner = switch_layout::active_owner();
        let owner_ok = owner.is_some_and(|o| {
            o.window().0 as isize == req.root as isize
                && switch_layout::active_input(o)
                    .is_some_and(|input| input.focus == req.input as isize)
        });
        let shown_ok = p.on_screen
            && !p.hiding
            && p.labels_ready()
            && p.placed_owner.is_some()
            && p.placed_owner == owner
            && p.anchor_owner == owner
            && p.labels_owner == owner;
        let gate = CueGate {
            auto_enabled: crate::glass::preference(crate::glass::AUTO) == 1,
            automatic: true,
            text_verified: true,
            layout_confirmed: true,
            current: owner_ok && shown_ok && crate::auto_edit::cue_still_valid(&req),
        };
        if matches!(p.cue.admit(req, gate, now), CueAdmit::Show) {
            p.kill_cue_timer();
            p.glyphs.clear();
            p.last_frame = None;
            p.place_current(false, false);
            p.sync_cue_timer(now);
        }
    });
}

fn on_cue_tick() {
    let _ = with_presenter(|p| {
        let now = ticks();
        p.kill_cue_timer();
        let step = p.cue.expire(now);
        let stale = p
            .cue
            .active()
            .is_some_and(|active| !crate::auto_edit::cue_still_valid(&active.request));
        let step = if stale { p.cue.clear() } else { step };
        if step.changed {
            p.glyphs.clear();
            p.last_frame = None;
            if p.on_screen && !p.hiding && p.placed_owner.is_some() {
                p.place_current(false, false);
            }
        }
        p.sync_cue_timer(now);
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct Seg {
    index: usize,
    x: i32,
    w: i32,
}

#[derive(Clone, Debug)]
struct BodyLayout {
    /// Total pill body width including the optional non-interactive cue slot.
    body_w: i32,
    /// Width of the layout-label region only (identical to body_w without a cue).
    label_w: i32,
    body_h: i32,
    capsule_y: i32,
    capsule_h: i32,
    segs: Vec<Seg>,
    cue: Option<CueGeometry>,
}

impl Default for BodyLayout {
    fn default() -> Self {
        Self {
            body_w: 0,
            label_w: 0,
            body_h: 0,
            capsule_y: 0,
            capsule_h: 0,
            segs: Vec::new(),
            cue: None,
        }
    }
}

#[derive(Clone, Debug)]
struct HitSnap {
    owner: FocusOwner,
    origin_x: i32,
    origin_y: i32,
    pill: Rect,
    segs: Vec<HitSeg>,
    active: usize,
    request_hkls: Vec<Option<isize>>,
    capsule: CapsulePose,
    track: Track,
}

impl HitSnap {
    fn same_targets(&self, other: &Self) -> bool {
        self.owner == other.owner && self.origin_x == other.origin_x && self.origin_y == other.origin_y
            && self.pill == other.pill && self.segs == other.segs && self.active == other.active
            && self.request_hkls == other.request_hkls && self.track == other.track
    }

    fn segment_for(&self, current: Option<FocusOwner>, x: i32, y: i32) -> Option<usize> {
        if current != Some(self.owner) {
            return None;
        }
        pill_geom::hit_segment(x, y, self.pill, &self.segs)
    }

    fn painted_segment(&self, current: Option<FocusOwner>, x: i32, y: i32) -> Option<usize> {
        if current != Some(self.owner) { return None; }
        pill_geom::painted_segment(x, y, self.pill, &self.segs)
    }

    fn switch_for(&self, current: Option<FocusOwner>, x: i32, y: i32) -> Option<(FocusOwner, isize)> {
        let index = self.segment_for(current, x, y)?;
        layout_codes::click_target(index, self.active)?;
        self.request_hkls.get(index).copied().flatten().map(|hkl| (self.owner, hkl))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CapsulePose { center: f64, width: f64 }

impl CapsulePose {
    fn from_edges(left: f64, width: f64) -> Self { Self { center: left + width * 0.5, width } }
    fn left(self) -> f64 { self.center - self.width * 0.5 }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Track { left: f64, right: f64 }

impl Track {
    fn clamp(&self, pose: CapsulePose) -> CapsulePose {
        let width = pose.width.clamp(0.0, (self.right - self.left).max(0.0));
        let min = self.left + width * 0.5;
        let max = (self.right - width * 0.5).max(min);
        CapsulePose { center: pose.center.clamp(min, max), width }
    }
}

#[derive(Clone, Copy)]
struct CapsuleSpring {
    from: CapsulePose,
    to: CapsulePose,
    peak: f64,
    velocity: f64, // physical pixels per millisecond
    start: u64,
    duration: u64,
}

impl CapsuleSpring {
    fn snap(pose: CapsulePose, now: u64) -> Self {
        Self { from: pose, to: pose, peak: pose.center, velocity: 0.0, start: now, duration: 0 }
    }

    fn settle(from: CapsulePose, to: CapsulePose, speed: f64, now: u64, bounce: f64, animate: bool) -> Self {
        if !animate || ((from.center - to.center).abs() < 0.01 && (from.width - to.width).abs() < 0.01) {
            return Self::snap(to, now);
        }
        // Single bounded damped arc, followed by a zero-slope return (no
        // repeated oscillation). Limit velocity to avoid a thrown capsule.
        let d = to.center - from.center;
        let peak = to.center + d.signum() * (d.abs() * 0.15).min(bounce);
        let sign = d.signum();
        let average = d.abs() / SPRING_APPROACH_MS as f64;
        let progress_speed = (speed * sign).clamp(-0.25 * average, 2.0 * average);
        Self { from, to, peak, velocity: sign * progress_speed, start: now,
            duration: SPRING_APPROACH_MS + SPRING_RETURN_MS }
    }

    fn arrived(self, now: u64) -> bool { now.saturating_sub(self.start) >= self.duration }

    fn sample(self, now: u64) -> (CapsulePose, f64) {
        if self.arrived(now) { return (self.to, 0.0); }
        let elapsed = now.saturating_sub(self.start);
        let (center, speed) = if elapsed < SPRING_APPROACH_MS {
            let dt = SPRING_APPROACH_MS as f64;
            let t = elapsed as f64 / dt;
            let v = self.velocity * dt;
            // Cubic Hermite: preserve the incoming velocity at the exact
            // last painted center; ease to zero velocity at the peak.
            let center = self.from.center + (self.peak - self.from.center) * smoothstep(t)
                + v * t * (1.0 - t) * (1.0 - t);
            let speed = ((self.peak - self.from.center) * 6.0 * t * (1.0 - t)
                + v * (1.0 - 4.0 * t + 3.0 * t * t)) / dt;
            (center, speed)
        } else {
            let dt = SPRING_RETURN_MS as f64;
            let t = (elapsed - SPRING_APPROACH_MS) as f64 / dt;
            let d = self.to.center - self.peak;
            (self.peak + d * smoothstep(t), d * 6.0 * t * (1.0 - t) / dt)
        };
        let t = elapsed as f64 / self.duration as f64;
        let width = self.from.width + (self.to.width - self.from.width) * smoothstep(t);
        (CapsulePose { center, width }, speed)
    }
}

fn smoothstep(t: f64) -> f64 { t * t * (3.0 - 2.0 * t) }

// UI-thread only. No OS capture calls while the cell is borrowed: capture
// changes can synchronously re-enter the window procedure.
thread_local! {
    static DRAG: RefCell<Option<Slide>> = const { RefCell::new(None) };
    static LIFT: Cell<Option<Lift>> = const { Cell::new(None) };
    static PREVIEW_POSTED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy)]
struct Lift { owner: FocusOwner, pose: CapsulePose, speed: f64 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Edge { First, Last }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DragRegion { Segment(usize), Edge(Edge), Corner, Approach }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DragStep { Continue, Release, Cancel }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PhysicalScope {
    input: InputTarget,
    desktop: isize,
    primary: VIRTUAL_KEY,
}

struct Slide {
    initial: HitSnap,
    grab: f64,
    press: (i32, i32),
    pose: CapsulePose,
    moved_at: u64,
    speed: f64,
    down_message: Option<u32>,
    input: Option<InputTarget>,
    desktop: Option<isize>,
    primary: VIRTUAL_KEY,
    started_at: u64,
    held_edge: Option<Edge>,
    latched_end: Option<Edge>,
}

impl Slide {
    fn begin(snap: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32, now: u64) -> Option<Self> {
        let index = snap.segment_for(current, x, y)?;
        (index == snap.active && snap.request_hkls.get(index).copied().flatten().is_some())
            .then(|| Self { initial: snap.clone(), grab: f64::from(x) - snap.capsule.center,
                press: (x, y), pose: snap.capsule, moved_at: now, speed: 0.0, down_message: None,
                input: None, desktop: None, primary: VK_LBUTTON, started_at: now,
                held_edge: None, latched_end: None })
    }

    fn valid(&self, frame: &HitSnap, current: Option<FocusOwner>) -> bool {
        self.initial.same_targets(frame) && current == Some(frame.owner)
    }

    fn owns_input(&self, current: Option<InputTarget>) -> bool {
        self.input.is_some() && self.input == current
    }

    fn same_primary(&self, mapped: VIRTUAL_KEY) -> bool { self.primary == mapped }

    fn sampling_scope(&self, input: InputTarget, desktop: isize, mapped: VIRTUAL_KEY) -> Option<PhysicalScope> {
        (self.owns_input(Some(input)) && self.desktop == Some(desktop) && self.same_primary(mapped))
            .then_some(PhysicalScope { input, desktop, primary: self.primary })
    }

    fn region(&self, frame: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<DragRegion> {
        if !self.valid(frame, current) { return None; }
        let body = frame.pill;
        let left = body.x;
        let right = left.saturating_add(body.w);
        let bottom = body.y.saturating_add(body.h);
        let outside_side = if x < left { Some(Edge::First) }
            else if x >= right { Some(Edge::Last) } else { None };
        if y >= body.y && y < bottom {
            return if let Some(index) = frame.painted_segment(current, x, y) {
                Some(DragRegion::Segment(index))
            } else {
                // Transparent corners stay non-actionable inside the body
                // extent, even when a terminal slot was previously latched.
                Some(outside_side.map_or(DragRegion::Corner, DragRegion::Edge))
            };
        }

        // Once genuinely past a side while held, leaving vertically is
        // natural. Keep that end while horizontally out, or up to 1/4
        // pill height inward. A painted re-entry still returns to live hit
        // testing; moving inward outside the lane abandons the end.
        let inward = (body.h / 4).max(1);
        let latched = self.latched_end.filter(|side| match side {
            Edge::First => x < left.saturating_add(inward),
            Edge::Last => x >= right.saturating_sub(inward),
        });
        if let Some(side) = latched { return Some(DragRegion::Edge(side)); }

        // A diagonal approach only buys half a pill height vertically, and
        // must be mostly horizontal from the original press. It can bridge
        // the last few pixels toward the side, but cannot select in bounds.
        let padding = (body.h / 2).max(1);
        let vertical_gap = if y < body.y { i64::from(body.y) - i64::from(y) }
            else { i64::from(y) - i64::from(bottom) + 1 };
        let dx = i64::from(x) - i64::from(self.press.0);
        let dy = (i64::from(y) - i64::from(self.press.1)).abs();
        if vertical_gap > i64::from(padding) || dx.abs() < dy.max(i64::from(inward)) { return None; }
        if let Some(side) = outside_side { return Some(DragRegion::Edge(side)); }
        let near_side = if dx < 0 { x.saturating_sub(left) < padding }
            else { right.saturating_sub(x) <= padding };
        near_side.then_some(DragRegion::Approach)
    }

    fn step(&mut self, region: Option<DragRegion>, down: Option<bool>, async_sample: bool, now: u64) -> DragStep {
        if now.saturating_sub(self.started_at) >= DRAG_CUTOFF_MS { return DragStep::Cancel; }
        match (region, down) {
            (Some(DragRegion::Edge(edge)), Some(false)) if async_sample && self.held_edge == Some(edge) => DragStep::Release,
            (Some(region), Some(true)) => {
                // A native motion can paint, but only a successful async
                // held sample proves this exact fallback channel at the edge.
                match region {
                    DragRegion::Edge(edge) => self.latched_end = Some(edge),
                    DragRegion::Segment(_) | DragRegion::Approach => self.latched_end = None,
                    DragRegion::Corner => {}
                }
                self.held_edge = match region {
                    DragRegion::Edge(edge) if async_sample || self.held_edge == Some(edge) => Some(edge),
                    _ => None,
                };
                DragStep::Continue
            }
            _ => DragStep::Cancel,
        }
    }

    fn follow(&mut self, x: i32, now: u64) -> bool {
        let proposed = CapsulePose { center: f64::from(x) - self.grab, width: self.pose.width };
        // If grabbed while a spring is overshooting the drag lane by a pixel,
        // the very first sample stays put. Only movement applies the clamp.
        if (proposed.center - self.pose.center).abs() < 0.0001 { return false; }
        self.move_capsule(self.initial.track.clamp(proposed), now)
    }

    fn follow_region(&mut self, region: Option<DragRegion>, x: i32, y: i32, now: u64) -> bool {
        let body = self.initial.pill;
        if y < body.y || y >= body.y.saturating_add(body.h) {
            if let Some(DragRegion::Edge(edge)) = region {
                let track = self.initial.track;
                let old = track.clamp(self.pose);
                let mut next = track.clamp(CapsulePose { center: f64::from(x) - self.grab, width: self.pose.width });
                // The vertical leg must not make the capsule jump or pull it
                // inward; further outward movement still follows the pointer.
                next.center = match edge {
                    Edge::First => next.center.min(old.center),
                    Edge::Last => next.center.max(old.center),
                };
                return self.move_capsule(next, now);
            }
        }
        self.follow(x, now)
    }

    fn move_capsule(&mut self, next: CapsulePose, now: u64) -> bool {
        if next == self.pose { return false; }
        let dt = now.saturating_sub(self.moved_at).max(8) as f64;
        self.speed = (next.center - self.pose.center) / dt;
        self.pose = next;
        self.moved_at = now;
        true
    }

    fn lift(&self, painted: &HitSnap, now: u64, carry: bool) {
        if self.initial.same_targets(painted) {
            let speed = if carry && now.saturating_sub(self.moved_at) < 85 { self.speed } else { 0.0 };
            LIFT.with(|lift| lift.set(Some(Lift { owner: painted.owner, pose: painted.capsule, speed })));
        }
    }

    fn destination(&self, frame: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<usize> {
        let i = match self.region(frame, current, x, y)? {
            DragRegion::Segment(i) => i,
            DragRegion::Edge(Edge::First) => frame.segs.first()?.index,
            DragRegion::Edge(Edge::Last) => frame.segs.last()?.index,
            DragRegion::Corner | DragRegion::Approach => return None,
        };
        (i != frame.active && frame.request_hkls.get(i).copied().flatten().is_some()).then_some(i)
    }

    fn finish(self, frame: &HitSnap, current: Option<FocusOwner>, x: i32, y: i32) -> Option<(FocusOwner, isize)> {
        let i = self.destination(frame, current, x, y)?;
        Some((frame.owner, frame.request_hkls[i]?))
    }
}

fn preview_wake() {
    let hwnd = pill_hwnd();
    PREVIEW_POSTED.with(|posted| {
        if hwnd.0.is_null() || posted.replace(true) { return; }
        if unsafe { PostMessageW(Some(hwnd), WM_PREVIEW, WPARAM(0), LPARAM(0)) }.is_err() { posted.set(false); }
    });
}

fn release_local_capture() {
    let hwnd = pill_hwnd();
    if hwnd.0.is_null() { return; }
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_DRAG);
        if GetCapture() == hwnd { let _ = ReleaseCapture(); }
    }
}

pub(crate) fn cancel_interaction() {
    if let Some(slide) = DRAG.with(|slot| slot.borrow_mut().take()) {
        if let Some(snap) = hit_snapshot() { slide.lift(&snap, ticks(), false); }
        release_local_capture();
        preview_wake();
    }
}

fn monitor_leave(hwnd: HWND) -> bool {
    let mut track = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    unsafe { TrackMouseEvent(&mut track) }.is_ok()
}

fn is_pending_local_up(slide: &Slide, frame: &HitSnap, current: Option<FocusOwner>,
    hwnd: HWND, still_captured: bool, next: Option<&MSG>) -> bool {
    let (Some(down), Some(next)) = (slide.down_message, next) else { return false; };
    if !still_captured || !slide.valid(frame, current)
        || next.hwnd != hwnd || next.message != WM_LBUTTONUP || next.wParam.0 & 1 != 0
        || next.time.wrapping_sub(down) >= (1 << 31) { return false; }
    let (x, y) = signed_point(next.lParam);
    matches!(slide.region(frame, current, x, y), Some(DragRegion::Segment(_) | DragRegion::Edge(_)))
}

fn peek_primary_button(hwnd: HWND) -> Option<MSG> {
    let mut next = MSG::default();
    // Only peek the next primary event; never search past a new press, and
    // never consume or dispatch the real button-up from a leave callback.
    unsafe { PeekMessageW(&mut next, Some(hwnd), WM_LBUTTONDOWN, WM_LBUTTONDBLCLK, PM_NOREMOVE) }
        .as_bool().then_some(next)
}

fn active_input_desktop() -> Option<isize> {
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.ok()?;
    let mut active = BOOL(0);
    // GetThreadDesktop returns a borrowed handle; don't close it. UOI_IO
    // confirms this desktop can receive input, e.g. not a locked desktop.
    unsafe {
        GetUserObjectInformationW(HANDLE(desktop.0), UOI_IO, Some((&mut active as *mut BOOL).cast()),
            std::mem::size_of::<BOOL>() as u32, None)
    }.ok()?;
    active.as_bool().then_some(desktop.0 as isize)
}

fn button_for_mapping(swapped: bool) -> VIRTUAL_KEY {
    if swapped { VK_RBUTTON } else { VK_LBUTTON }
}

fn mapped_primary() -> VIRTUAL_KEY {
    button_for_mapping(unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0)
}

fn sampling_scope(hwnd: HWND, snap: &HitSnap) -> Option<PhysicalScope> {
    if hwnd.0.is_null() || unsafe { GetCapture() } != hwnd { return None; }
    let desktop = active_input_desktop()?;
    let current = switch_layout::active_owner();
    let input = switch_layout::active_input(snap.owner)?;
    let mapped = mapped_primary();
    DRAG.with(|slot| {
        let slot = slot.borrow();
        let slide = slot.as_ref().filter(|slide| slide.valid(snap, current)
            && ticks().saturating_sub(slide.started_at) < DRAG_CUTOFF_MS)?;
        slide.sampling_scope(input, desktop, mapped)
    })
}

fn physical_primary(hwnd: HWND, snap: &HitSnap) -> Option<bool> {
    let before = sampling_scope(hwnd, snap)?;
    // GetAsyncKeyState has no independent error/status channel. Only treat
    // zero as a potential release with unchanged valid desktop/capture/input
    // on both sides of the call and a prior proven held sample at this edge.
    let down = unsafe { GetAsyncKeyState(i32::from(before.primary.0)) } < 0;
    (sampling_scope(hwnd, snap) == Some(before)).then_some(down)
}

fn drag_scope(hwnd: HWND) -> Option<HitSnap> {
    if hwnd.0.is_null() || unsafe { GetCapture() } != hwnd { return None; }
    let snap = hit_snapshot()?;
    let current = switch_layout::active_owner();
    let input = switch_layout::active_input(snap.owner);
    DRAG.with(|slot| slot.borrow().as_ref().is_some_and(|slide| slide.valid(&snap, current)
        && slide.owns_input(input) && slide.same_primary(mapped_primary())
        && ticks().saturating_sub(slide.started_at) < DRAG_CUTOFF_MS))
        .then_some(snap)
}

fn observe_drag(snap: &HitSnap, x: i32, y: i32, down: Option<bool>, async_sample: bool) {
    let current = switch_layout::active_owner();
    let now = ticks();
    let (step, changed) = DRAG.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(slide) = slot.as_mut() else { return (DragStep::Cancel, false); };
        let region = slide.region(snap, current, x, y);
        let step = slide.step(region, down, async_sample, now);
        let changed = step == DragStep::Continue && slide.follow_region(region, x, y, now);
        (step, changed || (slide.speed.abs()>0.001 && now.saturating_sub(slide.moved_at)<115))
    });
    match step {
        DragStep::Continue => if changed { preview_wake(); },
        DragStep::Release if sampling_scope(pill_hwnd(), snap).is_some() => finish_slide(x, y),
        DragStep::Release => cancel_interaction(),
        DragStep::Cancel => cancel_interaction(),
    }
}

fn defer_to_native(hwnd: HWND, snap: &HitSnap) -> bool {
    let Some(next) = peek_primary_button(hwnd) else { return false; };
    let current = switch_layout::active_owner();
    let captured = unsafe { GetCapture() } == hwnd;
    let valid_up = DRAG.with(|slot| slot.borrow().as_ref().is_some_and(|slide|
        is_pending_local_up(slide, snap, current, hwnd, captured, Some(&next))));
    // A native button-up (or new press) is authoritative. Never
    // infer a different result from the post-release pointer position.
    if !valid_up { cancel_interaction(); }
    true
}

fn poll_drag(hwnd: HWND) {
    if !DRAG.with(|slot| slot.borrow().is_some()) { return; }
    let Some(snap) = drag_scope(hwnd) else { cancel_interaction(); return; };
    if defer_to_native(hwnd, &snap) { return; }
    let down = physical_primary(hwnd, &snap);
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) }.is_err() { cancel_interaction(); return; }
    // An actual up can arrive between the first peek and sampling. Prefer
    // its authoritative coordinates whenever it has entered the queue.
    if down == Some(false) && defer_to_native(hwnd, &snap) { return; }
    let x = point.x.saturating_sub(snap.origin_x);
    let y = point.y.saturating_sub(snap.origin_y);
    // A nonforeground HWND can lose move/up outside its visible portion.
    // The fallback exists only for this exact local drag: no hook, no keyboard,
    // no idle polling, and never an up inferred without a prior held edge.
    observe_drag(&snap, x, y, down, true);
}

fn illuminate(x:Option<i32>) {
    let _=with_presenter(|p|{
        if !p.animate || p.hiding || !p.on_screen || p.palette.solid {return}
        let now=ticks();
        if let Some(x)=x {
            let prev=p.pointer;
            p.pointer=(x-p.metrics.shadow_pad) as f32-p.layout.body_w as f32/2.;
            p.pointer*=32./p.layout.body_h as f32;
            if p.hover.to==1. && prev==p.pointer {return}
            if p.hover.to!=1. {let _=monitor_leave(pill_hwnd());}
        }
        aim(&mut p.hover,now,if x.is_some(){1.}else{0.},105,false);
        preview_wake();
    });
}

fn motion(x: i32, y: i32, left: bool) {
    if !DRAG.with(|slot| slot.borrow().is_some()) { return; }
    let hwnd = pill_hwnd();
    if !left { poll_drag(hwnd); return; }
    let Some(snap) = drag_scope(hwnd) else { cancel_interaction(); return; };
    observe_drag(&snap, x, y, Some(true), false);
}

fn finish_slide(x: i32, y: i32) {
    let Some(slide) = DRAG.with(|slot| slot.borrow_mut().take()) else { return; };
    let primary = slide.primary;
    let desktop = slide.desktop;
    let request = hit_snapshot().and_then(|snap| {
        let now = ticks();
        let held = unsafe { GetCapture() } == pill_hwnd();
        let current = switch_layout::active_owner();
        let valid = held && now.saturating_sub(slide.started_at) < DRAG_CUTOFF_MS
            && slide.owns_input(switch_layout::active_input(snap.owner)) && slide.same_primary(mapped_primary())
            && slide.desktop.is_none_or(|started| active_input_desktop() == Some(started));
        let can_commit = valid && slide.destination(&snap, current, x, y).is_some();
        slide.lift(&snap, now, can_commit);
        if valid { slide.finish(&snap, current, x, y) } else { None }
    });
    release_local_capture();
    preview_wake();
    if let Some((owner, hkl)) = request {
        if primary == mapped_primary() && desktop.is_none_or(|started| active_input_desktop() == Some(started)) {
            switch_layout::request(owner, hkl);
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SubmittedFrame {
    origin_x: i32,
    origin_y: i32,
    w: i32,
    h: i32,
    surface: u64,
    hit: u64,
}

const HIDDEN_HIT: u64 = 0;

struct Presenter {
    glyphs: Vec<u8>,
    // Off-screen sample grid, retained only while this pill is visible.
    samples: Vec<u8>,
    backdrop: crate::backdrop::Backdrop,
    measured: Vec<i32>,
    palette: Palette,
    // Reuse the DIB when neither the optics nor the sampled region change.
    last_frame: Option<(CapsulePose,Motion)>,
    // Signature of the last bitmap successfully submitted to the layered window.
    submitted: Option<SubmittedFrame>,
    surface_hash: u64,
    backdrop_deadline: Option<u64>,
    hover: Travel,
    pointer: f32,
    press: Travel,
    contact: f32,
    format: Option<IDWriteTextFormat>,
    format_px: f32,
    cue_format: Option<IDWriteTextFormat>,
    cue_format_px: f32,
    cue: CueState,
    cue_deadline: Option<u64>,
    dib: Option<Dib>,
    settings: Option<UISettings>,
    cookie: Option<i64>,
    d2d: Option<ID2D1Factory>,
    dwrite: Option<IDWriteFactory>,
    wic: Option<IWICImagingFactory>,
    weight: Option<DWRITE_FONT_WEIGHT>,
    labels: Vec<PillLabel>,
    labels_owner: Option<FocusOwner>,
    active: usize,
    anchor: Rect,
    cursor: bool,
    anchor_owner: Option<FocusOwner>,
    placed_owner: Option<FocusOwner>,
    pending_show: bool,
    last_side: Option<pill_geom::Side>,
    side_flipped: bool,
    metrics: FrameMetrics,
    layout: BodyLayout,
    target_xy: (f64, f64),
    target_cap: (f64, f64),
    last_center: Option<(f64, f64)>,
    opacity: Travel,
    rise: Travel,
    capsule: CapsuleSpring,
    animate: bool,
    win_x: Travel,
    win_y: Travel,
    hiding: bool,
    on_screen: bool,
    timer_on: bool,
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.stop_timer();
        self.stop_backdrop_timer();
        self.stop_cue_timer();
        if let (Some(settings), Some(cookie)) = (self.settings.as_ref(), self.cookie.take()) {
            let _ = settings.RemoveColorValuesChanged(cookie);
        }
    }
}

impl Presenter {
    fn open() -> Self {
        let settings = UISettings::new().ok();
        let accent = read_accent_sources(settings.as_ref());
        let palette = Palette::system(accent);
        publish_accent(palette.accent());
        let cookie = settings.as_ref().and_then(|settings| {
            let handler = TypedEventHandler::<UISettings, IInspectable>::new(|_, _| {
                post_accent();
                Ok(())
            });
            settings.ColorValuesChanged(&handler).ok()
        });
        let now = ticks();
        Self {
            glyphs: Vec::new(), samples: Vec::new(), measured: Vec::new(), palette,
            backdrop: Default::default(),
            last_frame: None, submitted: None, surface_hash: 0, backdrop_deadline: None,
            hover: Travel::snap(0.,now), pointer:0.,
            press: Travel::snap(0., now), contact: 0.,
            format: None,
            format_px: 0.0,
            cue_format: None,
            cue_format_px: 0.0,
            cue: CueState::new(),
            cue_deadline: None,
            dib: None,
            settings,
            cookie,
            d2d: None, dwrite: None, wic: None, weight: None,
            labels: Vec::new(),
            labels_owner: None,
            active: 0,
            anchor: Rect { x: 0, y: 0, w: 0, h: 0 },
            cursor: false,
            anchor_owner: None,
            placed_owner: None,
            pending_show: false,
            last_side: None,
            side_flipped: false,
            metrics: frame_metrics(96),
            layout: BodyLayout::default(),
            target_xy: (0.0, 0.0),
            target_cap: (0.0, 0.0),
            last_center: None,
            opacity: Travel::snap(0.0, now),
            rise: Travel::snap(0.0, now),
            capsule: CapsuleSpring::snap(CapsulePose::default(), now),
            animate: animations_enabled(),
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
            if self.on_screen {
                self.hide_now();
            }
            self.anchor_owner = None;
            self.pending_show = false;
            self.last_side = None;
            self.side_flipped = false;
            return;
        };
        if fresh {
            self.last_side = None;
            self.side_flipped = false;
        }
        if !self.layout_now() {
            self.pending_show = false;
            cancel_interaction();
            self.hide_now();
            return;
        }
        let side_flipped = self.side_flipped;
        self.placed_owner = Some(owner);
        self.last_frame = None;
        self.pending_show = false;
        let now = ticks();
        let (tx, ty) = self.target_xy;
        let (cx, cw) = self.target_cap;
        if !self.animate {
            self.snap_motion(now);
            self.hiding = false;
        } else if fresh {
            let rise = self.metrics.rise.max(0) as f64;
            self.opacity = Travel::new(0.0, 1.0, now, SHOW_MS);
            self.rise = Travel::new(rise, 0.0, now, SHOW_MS);
            self.win_x = Travel::snap(tx, now);
            self.win_y = Travel::snap(ty, now);
            self.capsule = CapsuleSpring::snap(CapsulePose::from_edges(cx, cw), now);
            LIFT.with(|lift| lift.set(None));
            self.hiding = false;
        } else if reversing {
            self.opacity.retarget(now, 1.0, SHOW_MS);
            self.rise.retarget(now, 0.0, SHOW_MS);
            self.hiding = false;
            self.aim_motion(now, tx, ty, cx, cw, side_flipped);
        } else {
            self.aim_motion(now, tx, ty, cx, cw, side_flipped);
        }
        self.last_center = Some(anchor_center(self.anchor, self.cursor));
        if !self.redraw(now) {
            cancel_interaction();
            self.hide_now();
            return;
        }
        if fresh || reversing {
            show_window();
            self.on_screen = true;
        }
        self.sync_timer(now);
    }

    fn aim_motion(&mut self, now: u64, tx: f64, ty: f64, cx: f64, cw: f64, side_flipped: bool) {
        let (snap_x, snap_y) = match self.last_center {
            Some(prev) => {
                let next = anchor_center(self.anchor, self.cursor);
                motion_snap(distance(prev, next), self.metrics.dpi, side_flipped)
            }
            None => (true, true),
        };
        aim(&mut self.win_x, now, tx, MOVE_MS, snap_x);
        // A sticky above/below flip must never ease vertically across the
        // caret/text between the old and new side.
        aim(&mut self.win_y, now, ty, MOVE_MS, snap_y);
        self.aim_capsule(now, CapsulePose::from_edges(cx, cw));
    }

    fn snap_motion(&mut self, now: u64) {
        let (x, y) = self.target_xy;
        let (cx, cw) = self.target_cap;
        self.win_x = Travel::snap(x, now);
        self.win_y = Travel::snap(y, now);
        self.opacity = Travel::snap(1.0, now);
        self.rise = Travel::snap(0.0, now);
        self.capsule = CapsuleSpring::snap(CapsulePose::from_edges(cx, cw), now);
        LIFT.with(|lift| lift.set(None));
    }

    fn aim_capsule(&mut self, now: u64, to: CapsulePose) {
        let lift = LIFT.with(|lift| lift.take()).filter(|lift| self.placed_owner == Some(lift.owner));
        if lift.is_none() && self.capsule.to == to { return; }
        let (model, model_speed) = self.capsule.sample(now);
        let (from, speed) = lift.map_or_else(|| {
            let from = hit_snapshot().filter(|snap| self.placed_owner == Some(snap.owner))
                .map_or(model, |snap| snap.capsule);
            (from, model_speed)
        }, |lift| (lift.pose, lift.speed));
        self.capsule = CapsuleSpring::settle(from, to, speed, now,
            f64::from(pill_geom::px(7, self.metrics.dpi)), self.animate);
    }

    fn begin_hide(&mut self) {
        cancel_interaction();
        free_hit();
        // The cue is transient feedback for the visible pill only; focus loss
        // or dismissal never leaves its timer or state behind.
        self.cue.clear();
        self.kill_cue_timer();
        if !self.on_screen {
            // Cancel any pending show_at that was waiting for labels.
            self.anchor_owner = None;
            self.placed_owner = None;
            self.pending_show = false;
            self.last_side = None;
            self.side_flipped = false;
            return;
        }
        let now = ticks();
        let current = self.opacity.sample(now);
        if !self.animate || current <= 0.001 {
            self.hide_now();
            self.sync_timer(now);
            return;
        }
        self.opacity.retarget(now, 0.0, HIDE_MS);
        let frozen = self.rise.sample(now);
        self.rise = Travel::snap(frozen, now);
        self.hiding = true;
        if !self.redraw(now) {
            self.hide_now();
        }
        self.sync_timer(now);
    }

    fn hide_now(&mut self) {
        self.stop_timer();
        self.stop_backdrop_timer();
        self.cue.clear();
        self.kill_cue_timer();
        let hwnd = pill_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        self.dib = None;
        self.samples = Vec::new();
        self.backdrop.clear();
        self.last_frame = None;
        self.submitted = None;
        self.surface_hash = 0;
        self.hover=Travel::snap(0.,ticks());
        self.press = Travel::snap(0., ticks());
        if self.glyphs.capacity() > 65536 { self.glyphs = Vec::new(); }
        self.on_screen = false;
        self.hiding = false;
        self.anchor_owner = None;
        self.placed_owner = None;
        self.pending_show = false;
        self.last_side = None;
        self.side_flipped = false;
        self.last_center = None;
        LIFT.with(|lift| lift.set(None));
        free_hit();
    }

    fn layout_now(&mut self) -> bool {
        if !self.labels_ready() {
            return false;
        }
        let Some((dpi, work)) = monitor_work(self.anchor, self.cursor) else {
            return false;
        };
        let mut metrics = frame_metrics(dpi);
        if !self.ensure_format(metrics.font_px) {
            return false;
        }
        let Some(widths) = self.measure_labels() else {
            return false;
        };
        let cue_width = self.measure_cue(&metrics);
        let mut body = layout_body_cue(&widths, &metrics, cue_width);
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
            let cue_width = self.measure_cue(&metrics);
            body = layout_body_cue(&widths, &metrics, cue_width);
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
                let cue_width = self.measure_cue(&metrics);
                body = layout_body_cue(&widths, &metrics, cue_width);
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
        let placement = pill_geom::place_sticky(
            &pill_geom::PlaceInput {
                anchor: self.anchor,
                cursor_fallback: self.cursor,
                pill_body: (body.body_w, body.body_h),
                shadow_pad: metrics.shadow_pad,
                work,
                gap,
            },
            self.last_side,
            pill_geom::px(4, dpi),
        );
        self.side_flipped = update_side(&mut self.last_side, placement.side);
        self.target_cap = capsule_target(&body, self.active, metrics.shadow_pad);
        self.target_xy = (placement.x as f64, placement.y as f64);
        if self.layout.body_w != body.body_w
            || self.layout.body_h != body.body_h
            || self.metrics.dpi != metrics.dpi
            || self.layout.cue != body.cue
        {
            self.glyphs.clear();
        }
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
        if self.dwrite.is_none() {
            self.dwrite = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
            self.weight = self.dwrite.as_ref().and_then(choose_weight);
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
        self.glyphs.clear(); self.measured.clear();
        self.format = Some(format);
        self.format_px = size;
        true
    }

    fn ensure_cue_format(&mut self, size: f32) -> bool {
        if size <= 0.0 {
            return false;
        }
        if self.cue_format.is_some() && (self.cue_format_px - size).abs() < 0.01 {
            return true;
        }
        if self.dwrite.is_none() {
            self.dwrite = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
            self.weight = self.dwrite.as_ref().and_then(choose_weight);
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
        self.glyphs.clear();
        self.cue_format = Some(format);
        self.cue_format_px = size;
        true
    }

    /// Measure the compact cue text only while a cue is active. DPI/shrink
    /// scaling flows through metrics.font_px so the cue follows the pill.
    fn measure_cue(&mut self, metrics: &FrameMetrics) -> Option<i32> {
        let active = self.cue.active()?;
        let size = edit_guard::cue_font_px(metrics.font_px);
        if !self.ensure_cue_format(size) {
            return None;
        }
        let dwrite = self.dwrite.as_ref()?;
        let format = self.cue_format.as_ref()?;
        measure_text(dwrite, format, active.request.kind.text())
    }

    fn measure_labels(&mut self) -> Option<Vec<i32>> {
        if !self.measured.is_empty() {return Some(self.measured.clone());}
        let dwrite = self.dwrite.as_ref()?;
        let format = self.format.as_ref()?;
        let mut widths = Vec::with_capacity(self.labels.len());
        for label in &self.labels {
            widths.push(measure_text(dwrite, format, &label.text)?);
        }
        self.measured.clone_from(&widths);
        Some(widths)
    }

    fn redraw(&mut self, now: u64) -> bool {
        let ok = self.draw_once(now);
        if !ok {
            free_hit();
            self.submitted = None;
            cancel_interaction();
        }
        ok
    }

    fn draw_once(&mut self, now: u64) -> bool {
        let Some(owner) = self.placed_owner else {
            return false;
        };
        if self.layout.segs.is_empty() {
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
        let track = Track { left: f64::from(pad + metrics.inset),
            right: f64::from(pad + self.layout.label_w - metrics.inset) };
        let mut snap = HitSnap {
            owner,
            origin_x,
            origin_y,
            pill,
            segs,
            active: self.active,
            request_hkls: self.labels.iter().map(|label| label.request_hkl).collect(),
            capsule: CapsulePose::default(),
            track,
        };
        let (invalid, drag_pose) = DRAG.with(|slot| match slot.borrow().as_ref() {
            Some(slide) if slide.valid(&snap, switch_layout::active_owner()) => (false, Some(slide.pose)),
            Some(_) => (true, None),
            None => (false, None),
        });
        if invalid { cancel_interaction(); }
        let (cx, cw) = self.target_cap;
        self.aim_capsule(now, CapsulePose::from_edges(cx, cw));
        // Let the spring use a little of the side inset, never leave the
        // pill body. Pointer movement itself stays inside the tighter lane.
        let spring_track = Track { left: f64::from(pad + 1),
            right: f64::from(pad + self.layout.label_w - 1) };
        snap.capsule = drag_pose.unwrap_or_else(|| spring_track.clamp(self.capsule.sample(now).0));
        let scale = metrics.outer_h as f64 / 32.;
        let (speed, contact) = DRAG.with(|slot| {
            let s=slot.borrow();
            match s.as_ref().filter(|_| drag_pose.is_some()) {
                Some(s) => (s.speed * (1.-(now.saturating_sub(s.moved_at) as f64/90.).min(1.)), Some(s.grab)),
                None => (self.capsule.sample(now).1, None),
            }
        });
        let pressed = if contact.is_some() && self.animate {1.} else {0.};
        aim(&mut self.press,now,pressed,90,!self.animate);
        if let Some(grab)=contact { self.contact=(grab/scale) as f32; }
        let velocity=if self.animate {(speed/scale).clamp(-1.,1.) as f32} else {0.};
        if drag_pose.is_some() {
            snap.capsule.width += 3.6*scale*(velocity.abs() as f64/0.32).min(1.);
            snap.capsule = track.clamp(snap.capsule);
        }
        let motion=Motion{velocity,press:self.press.sample(now) as f32,contact:self.contact,
            hover:if self.animate {self.hover.sample(now) as f32}else{0.},pointer:self.pointer};
        let cap=snap.capsule;
        let steady=opacity>=1. && rise_px==0;
        let px_per_unit = metrics.outer_h as f32 / 32.0;
        if self.backdrop.prepare(
            pill_hwnd(), origin_x, origin_y.saturating_add(rise_px), w, h, now,
            self.palette.refract && !self.palette.solid && !self.hiding,
            px_per_unit,
        ) {
            self.last_frame = None;
        }
        if !steady || self.last_frame!=Some((cap,motion)) || self.glyphs.is_empty() ||
            !self.dib.as_ref().is_some_and(|d|d.w==w && d.h==h) {
            self.last_frame=None;
            if self.compose(w,h,cap,motion,rise_px,opacity).is_none(){return false}
            if steady { self.last_frame=Some((cap,motion)); }
        }
        let bitmap=self.dib.as_ref().unwrap().bitmap;
        let hiding = self.hiding;
        let surface = self.surface_hash;
        let hit = if hiding { HIDDEN_HIT } else { hit_digest(&snap) };
        if let Some(last) = self.submitted {
            if same_submission(&last, origin_x, origin_y, w, h, surface) {
                if hiding {
                    if last.hit != HIDDEN_HIT {
                        free_hit();
                        self.submitted = Some(SubmittedFrame { hit: HIDDEN_HIT, ..last });
                    }
                    return true;
                }
                let hit_present = !HIT.load(Ordering::Acquire).is_null();
                if last.hit == hit && hit_present {
                    return true;
                }
                publish_hit(snap);
                self.submitted = Some(SubmittedFrame { hit, ..last });
                return true;
            }
        }
        let ticket = SubmittedFrame { origin_x, origin_y, w, h, surface, hit };
        if submit_frame(snap, || unsafe {layered_update(pill_hwnd(), bitmap, w, h, origin_x, origin_y)}, |s| {
            if hiding { free_hit(); } else { publish_hit(s); }
        }) {
            self.submitted = Some(ticket);
            true
        } else {
            false
        }
    }

    // Rasterize type only on layout/font changes. A single coverage byte per
    // glyph pixel lets the animated lens recolor even partially covered text.
    fn ensure_glyphs(&mut self, factor: u32)->Option<()> {
        let w=self.layout.body_w as u32 * factor;
        let h=self.layout.body_h as u32;
        if w==0 || h==0 {return None}
        if self.glyphs.len()==w as usize*h as usize*factor as usize {return Some(())}
        unsafe {
            if self.d2d.is_none() { self.d2d=D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED,None).ok(); }
            if self.wic.is_none() { self.wic=CoCreateInstance(&CLSID_WICImagingFactory,None::<&IUnknown>,CLSCTX_INPROC_SERVER).ok(); }
            let bitmap=self.wic.as_ref()?.CreateBitmap(w,h,&GUID_WICPixelFormat32bppPBGRA,WICBitmapCacheOnLoad).ok()?;
            let target=create_wic_target(self.d2d.as_ref()?,&bitmap)?;
            // Sample diagonals twice horizontally while letting DirectWrite
            // hint the baseline and cap height to whole display rows.
            target.SetDpi(96. * factor as f32, 96.);
            let brush=solid_brush(&target,&d2d_color((255,255,255),1.))?;
            let format=self.format.as_ref()?;
            target.BeginDraw();
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.Clear(Some(&D2D1_COLOR_F::default()));
            draw_labels(&target,format,&self.layout,&self.labels,&brush);
            if let (Some(slot), Some(active), Some(cue_format)) =
                (self.layout.cue, self.cue.active(), self.cue_format.as_ref())
            {
                draw_cue(
                    &target,
                    cue_format,
                    self.layout.body_h,
                    slot,
                    active.request.kind.text(),
                    &brush,
                );
            }
            target.EndDraw(None,None).ok()?;
            drop(brush); drop(target);
            let mut buf=vec![0u8;w as usize*h as usize*4];
            bitmap.CopyPixels(std::ptr::null(),4*w,&mut buf).ok()?;
            self.glyphs.clear();
            self.glyphs.reserve_exact(w as usize * h as usize * factor as usize);
            for row in buf.chunks_exact(w as usize * 4) {
                for _ in 0..factor {
                    self.glyphs.extend(row.chunks_exact(4).map(|p| p[3]));
                }
            }
        }
        Some(())
    }

    fn compose(&mut self,w:i32,h:i32,cap:CapsulePose,motion:Motion,rise:i32,opacity:f64)->Option<()> {
        if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {return None}
        let pad=self.metrics.shadow_pad;
        if w!=self.layout.body_w+2*pad || h!=self.layout.body_h+2*pad {return None}
        let factor = sample_factor(w, h, self.layout.body_h);
        self.ensure_glyphs(factor as u32)?;
        if !self.ensure_dib(w,h){return None}
        let dib=self.dib.as_mut()?;
        // create_dib allocated a top-down 32-bpp DIB with exactly this stride.
        // It is deselected from the GDI DC between UpdateLayeredWindow calls.
        let pixels=unsafe{std::slice::from_raw_parts_mut(dib.bits,w as usize*h as usize*4)};
        let lens = Lens {
            w: w as usize * factor,
            h: h as usize * factor,
            pad: pad as usize * factor,
            height: self.layout.body_h as usize * factor,
            center: cap.center as f32 * factor as f32,
            width: cap.width as f32 * factor as f32,
            cap_h: self.layout.capsule_h as f32 * factor as f32,
            motion,
            palette: self.palette,
        };
        if factor == 2 {
            let len = lens.w * lens.h * 4;
            if self.samples.len() < len {
                self.samples.reserve_exact(len - self.samples.len());
            }
            self.samples.resize(len, 0);
            lens.draw(&mut self.samples, &self.glyphs, self.backdrop.frame());
            resolve_2x(&self.samples, pixels, w as usize);
        } else {
            self.samples = Vec::new();
            lens.draw(pixels, &self.glyphs, self.backdrop.frame());
        }
        shift_rows(pixels,w as usize*4,h as usize,rise.max(0) as usize);
        scale_premul(pixels,opacity);
        let hash = hash_bytes(pixels);
        self.surface_hash = hash;
        Some(())
    }

    #[cfg(test)]
    fn render_pixels(&mut self,w:i32,h:i32,x:f32,width:f32)->Option<Vec<u8>> {
        self.compose(w,h,CapsulePose::from_edges(x as f64,width as f64),Motion::default(),0,1.)?;
        Some(unsafe{std::slice::from_raw_parts(self.dib.as_ref()?.bits,w as usize*h as usize*4)}.to_vec())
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
        self.sync_anim_timer(now);
        self.sync_backdrop_timer(now);
    }

    fn sync_anim_timer(&mut self, now: u64) {
        let want = self.animate && self.on_screen && !self.settled(now);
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

    /// One-shot TTL/fade wake on the pill HWND, armed only while a backdrop
    /// frame is alive and the pill is on screen. While the animation timer is
    /// already redrawing every 16 ms, only the exact column-expiry boundary
    /// needs a separate wake; otherwise the stationary fade schedule (one
    /// wake at fade start, ~32 ms fade ticks, final expiry) drives redraws.
    fn sync_backdrop_timer(&mut self, now: u64) {
        // Defensive: if a sync runs after an expired/fading frame was missed,
        // drop/recompose it now instead of arming nothing while stale pixels
        // stay on screen. At the same `now` this is a no-op after a redraw.
        if !self.on_screen {
            self.backdrop.clear();
        } else if self.backdrop.expire(now) {
            self.last_frame = None;
            if !self.redraw(now) {
                self.hide_now();
                return;
            }
        }
        let want = if self.on_screen {
            let wake = self.backdrop.next_wake(now);
            let expiry = self.backdrop.next_expiry_wake(now);
            backdrop_timer_target(self.on_screen, self.timer_on, wake, expiry)
        } else {
            None
        };
        if want == self.backdrop_deadline {
            return;
        }
        self.kill_backdrop_timer();
        let Some(deadline) = want else {
            return;
        };
        let hwnd = pill_hwnd();
        if hwnd.0.is_null() {
            self.on_backdrop_timer_failure();
            return;
        }
        let ms = backdrop_timer_ms(deadline, now);
        let id = unsafe { SetTimer(Some(hwnd), TIMER_BACKDROP, ms, None) };
        if id != 0 {
            self.backdrop_deadline = Some(deadline);
        } else {
            // Never leave a captured frame that has no future wake: drop it
            // and switch to live fallback immediately (no polling/retry loop).
            self.on_backdrop_timer_failure();
        }
    }

    /// Timer infrastructure failed (SetTimer returned 0 or the pill HWND was
    /// unavailable): invalidate the captured frame and recompose live once;
    /// hide if even that redraw fails.
    fn on_backdrop_timer_failure(&mut self) {
        self.backdrop_deadline = None;
        let had = self.backdrop.invalidate();
        if had {
            self.last_frame = None;
            if self.on_screen {
                let now = ticks();
                if !self.redraw(now) {
                    self.hide_now();
                }
            }
        }
    }

    fn kill_backdrop_timer(&mut self) {
        let hwnd = pill_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_BACKDROP);
            }
        }
        self.backdrop_deadline = None;
    }

    fn stop_backdrop_timer(&mut self) {
        self.kill_backdrop_timer();
    }

    /// One-shot cue expiry wake on the pill HWND. Armed only while a cue is
    /// active and the pill is visible; no recurring tick or idle wake exists.
    fn sync_cue_timer(&mut self, now: u64) {
        let want = if self.on_screen && !self.hiding {
            self.cue
                .active()
                .filter(|active| now < active.expires_at)
                .map(|active| active.expires_at)
        } else {
            None
        };
        if want == self.cue_deadline {
            return;
        }
        self.kill_cue_timer();
        let Some(deadline) = want else {
            return;
        };
        let hwnd = pill_hwnd();
        if hwnd.0.is_null() {
            self.on_cue_timer_failure();
            return;
        }
        let ms = deadline.saturating_sub(now).clamp(1, u32::MAX as u64) as u32;
        let id = unsafe { SetTimer(Some(hwnd), TIMER_CUE, ms, None) };
        if id != 0 {
            self.cue_deadline = Some(deadline);
        } else {
            // Never leave a cue state with no expiry wake: clear it now.
            self.on_cue_timer_failure();
        }
    }

    fn on_cue_timer_failure(&mut self) {
        self.kill_cue_timer();
        if self.cue.clear().changed {
            self.glyphs.clear();
            self.last_frame = None;
            if self.on_screen && !self.hiding && self.placed_owner.is_some() {
                let now = ticks();
                self.place_current(false, false);
                self.sync_cue_timer(now);
            }
        }
    }

    fn kill_cue_timer(&mut self) {
        let hwnd = pill_hwnd();
        if !hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_CUE);
            }
        }
        self.cue_deadline = None;
    }

    fn stop_cue_timer(&mut self) {
        self.kill_cue_timer();
    }

    fn settled(&self, now: u64) -> bool {
        self.hover.arrived(now) && self.press.arrived(now) && self.opacity.arrived(now)
            && self.rise.arrived(now)
            && self.capsule.arrived(now)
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

fn backdrop_timer_ms(deadline: u64, now: u64) -> u32 {
    deadline.saturating_sub(now).clamp(1, u32::MAX as u64) as u32
}

/// Shared scheduling policy: hidden pills never arm a wake; with the
/// animation timer running the exact expiry wake is kept (fade frames come
/// from the 16 ms animation redraws); when settled the fade schedule is used.
fn backdrop_timer_target(
    on_screen: bool,
    anim_timer_on: bool,
    next_wake: Option<u64>,
    next_expiry: Option<u64>,
) -> Option<u64> {
    if !on_screen {
        None
    } else if anim_timer_on {
        next_expiry
    } else {
        next_wake
    }
}

fn same_submission(
    last: &SubmittedFrame,
    origin_x: i32,
    origin_y: i32,
    w: i32,
    h: i32,
    surface: u64,
) -> bool {
    last.origin_x == origin_x
        && last.origin_y == origin_y
        && last.w == w
        && last.h == h
        && last.surface == surface
}

// At 100–150% scaling the glass highlight is narrower than one pixel.
// Cap the temporary 2x2 surface at 512 KiB, even on long layout lists.
fn sample_factor(w: i32, h: i32, body_h: i32) -> usize {
    if body_h <= 48 && w as usize * h as usize <= 32 * 1024 { 2 } else { 1 }
}

// Resolve in premultiplied space to avoid dark halos on light desktops.
fn resolve_2x(src: &[u8], dst: &mut [u8], width: usize) {
    debug_assert_eq!(src.len(), dst.len() * 4);
    for (rows, out) in src.chunks_exact(width * 16).zip(dst.chunks_exact_mut(width * 4)) {
        let (top, bottom) = rows.split_at(width * 8);
        for ((a, b), pixel) in top.chunks_exact(8).zip(bottom.chunks_exact(8)).zip(out.chunks_exact_mut(4)) {
            for i in 0..4 {
                let value = a[i] as u16 + a[i+4] as u16 + b[i] as u16 + b[i+4] as u16;
                pixel[i] = ((value + 2) >> 2) as u8;
            }
        }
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
    layout_body_cue(text_widths, metrics, None)
}

/// Label segments and capsule geometry are computed from the layout labels
/// only; the optional cue slot is appended after them and never enters the
/// click/drag hit segments or the capsule track.
fn layout_body_cue(
    text_widths: &[i32],
    metrics: &FrameMetrics,
    cue_text_width: Option<i32>,
) -> BodyLayout {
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
    let label_right = x;
    let label_w = if text_widths.is_empty() {
        0
    } else {
        label_right.saturating_add(metrics.inset)
    };
    let mut body_w = label_w;
    let mut cue = None;
    if !text_widths.is_empty() {
        if let Some(text_w) = cue_text_width {
            let geom = edit_guard::cue_geometry(
                label_right,
                metrics.inset,
                metrics.gap,
                text_w,
                edit_guard::cue_pad_x(metrics.pad_x),
            );
            body_w = geom.body_w;
            cue = Some(geom);
        }
    }
    let capsule_h = metrics.capsule_h.min(metrics.outer_h.max(0));
    BodyLayout {
        body_w,
        label_w,
        body_h: metrics.outer_h,
        capsule_y: (metrics.outer_h - capsule_h) / 2,
        capsule_h,
        segs,
        cue,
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
            body_x + body.label_w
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

/// Track the sticky above/below side and report whether it flipped.
fn update_side(last: &mut Option<pill_geom::Side>, next: pill_geom::Side) -> bool {
    let flipped = last.is_some_and(|previous| previous != next);
    *last = Some(next);
    flipped
}

/// Decide per-axis snapping. A side flip always snaps vertically so the pill
/// never eases across the caret/text between above and below.
fn motion_snap(distance: f64, dpi: u32, side_flipped: bool) -> (bool, bool) {
    let base = !eases_position(distance, dpi);
    (base, base || side_flipped)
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

fn d2d_color(rgb: (u8, u8, u8), alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: rgb.0 as f32 / 255.0,
        g: rgb.1 as f32 / 255.0,
        b: rgb.2 as f32 / 255.0,
        a: alpha,
    }
}

fn solid_brush(target: &ID2D1RenderTarget, color: &D2D1_COLOR_F) -> Option<ID2D1Brush> {
    let brush = unsafe { target.CreateSolidColorBrush(color, None).ok()? };
    brush.cast().ok()
}

fn draw_labels(
    target: &ID2D1RenderTarget,
    format: &IDWriteTextFormat,
    layout: &BodyLayout,
    labels: &[PillLabel],
    brush: &ID2D1Brush,
) {
    unsafe {
        let pad = 0.;
        let top = pad;
        let bottom = pad + layout.body_h as f32;
        for (seg, label) in layout.segs.iter().zip(labels.iter()) {
            let left = pad + seg.x as f32;
            let right = left + seg.w as f32;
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

/// Draw the compact verified-edit cue into the cue slot appended inside the
/// pill body. Same coverage plane/DirectWrite target as labels, so palette,
/// high contrast, DPI scaling and glass optics apply unchanged; the slot is
/// not part of hit-testing and never activates the window.
unsafe fn draw_cue(
    target: &ID2D1RenderTarget,
    format: &IDWriteTextFormat,
    body_h: i32,
    slot: CueGeometry,
    text: &str,
    brush: &ID2D1Brush,
) {
    if text.is_empty() {
        return;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let rect = D2D_RECT_F {
        left: slot.cue_x as f32,
        top: 0.0,
        right: slot.cue_x.saturating_add(slot.cue_w) as f32,
        bottom: body_h as f32,
    };
    unsafe {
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

fn window_alive(hwnd: HWND) -> bool {
    !hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)).as_bool() }
}

fn display_placement_valid(
    on_screen: bool,
    anchor_owner: Option<FocusOwner>,
    labels_owner: Option<FocusOwner>,
    active_owner: Option<FocusOwner>,
    alive: bool,
) -> bool {
    on_screen
        && anchor_owner.is_some()
        && anchor_owner == active_owner
        && anchor_owner == labels_owner
        && alive
}

/// Shrink a monitor work rectangle by `margin` on every side, rejecting
/// degenerate or overflowing rectangles instead of fabricating a fallback.
fn work_from_monitor(work: windows::Win32::Foundation::RECT, margin: i32) -> Option<Rect> {
    let margin = i64::from(margin.max(0));
    let left = i64::from(work.left).checked_add(margin)?;
    let top = i64::from(work.top).checked_add(margin)?;
    let right = i64::from(work.right).checked_sub(margin)?;
    let bottom = i64::from(work.bottom).checked_sub(margin)?;
    let w = right.checked_sub(left)?;
    let h = bottom.checked_sub(top)?;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(Rect {
        x: i32::try_from(left).ok()?,
        y: i32::try_from(top).ok()?,
        w: i32::try_from(w).ok()?,
        h: i32::try_from(h).ok()?,
    })
}

fn monitor_work(anchor: Rect, cursor: bool) -> Option<(u32, Rect)> {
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
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let dpi = dpi_of(monitor);
        let margin = pill_geom::px(4, dpi);
        work_from_monitor(info.rcWork, margin).map(|work| (dpi, work))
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

const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

fn hash_u64(mut hash: u64, value: u64) -> u64 {
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn hit_digest(snap: &HitSnap) -> u64 {
    let mut hash = FNV_OFFSET;
    hash = hash_u64(hash, snap.owner.hwnd as u64);
    hash = hash_u64(hash, snap.owner.epoch);
    hash = hash_u64(hash, snap.origin_x as i64 as u64);
    hash = hash_u64(hash, snap.origin_y as i64 as u64);
    hash = hash_u64(hash, snap.pill.x as i64 as u64);
    hash = hash_u64(hash, snap.pill.y as i64 as u64);
    hash = hash_u64(hash, snap.pill.w as i64 as u64);
    hash = hash_u64(hash, snap.pill.h as i64 as u64);
    hash = hash_u64(hash, snap.active as u64);
    hash = hash_u64(hash, snap.segs.len() as u64);
    for seg in &snap.segs {
        hash = hash_u64(hash, seg.index as u64);
        hash = hash_u64(hash, seg.x0 as i64 as u64);
        hash = hash_u64(hash, seg.x1 as i64 as u64);
    }
    hash = hash_u64(hash, snap.request_hkls.len() as u64);
    for hkl in &snap.request_hkls {
        match hkl {
            Some(value) => {
                hash = hash_u64(hash, 1);
                hash = hash_u64(hash, *value as u64);
            }
            None => hash = hash_u64(hash, 0),
        }
    }
    hash = hash_u64(hash, snap.capsule.center.to_bits());
    hash = hash_u64(hash, snap.capsule.width.to_bits());
    hash = hash_u64(hash, snap.track.left.to_bits());
    hash = hash_u64(hash, snap.track.right.to_bits());
    hash | 1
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

/// Prefer the 32-bit screen cursor over the 16-bit signed NCHITTEST lParam so
/// cursors on multi-monitor coordinates beyond ±32767 resolve correctly.
fn hit_test_point(cursor: Option<POINT>, lparam: LPARAM) -> (i32, i32) {
    match cursor {
        Some(point) => (point.x, point.y),
        None => signed_point(lparam),
    }
}

fn nchit(screen_x: i32, screen_y: i32) -> LRESULT {
    let Some(snap) = hit_snapshot() else {
        return LRESULT(HTTRANSPARENT as isize);
    };
    let x = screen_x - snap.origin_x;
    let y = screen_y - snap.origin_y;
    let current = switch_layout::active_owner();
    let local_drag = DRAG.with(|slot| slot.borrow().as_ref().is_some_and(|slide| slide.valid(&snap, current)));
    let hit = if local_drag { snap.painted_segment(current, x, y) } else { snap.segment_for(current, x, y) };
    if hit.is_some() {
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
    } else if let Some(mut slide) = Slide::begin(&snap, current, x, y, ticks()) {
        let Some(input) = switch_layout::active_input(snap.owner) else { return; };
        slide.input = Some(input);
        slide.desktop = active_input_desktop();
        slide.primary = mapped_primary();
        slide.down_message = Some(unsafe { GetMessageTime() } as u32);
        let hwnd = pill_hwnd();
        if hwnd.0.is_null() { return; }
        unsafe { SetCapture(hwnd); }
        if unsafe { GetCapture() } != hwnd { return; }
        if unsafe { SetTimer(Some(hwnd), TIMER_DRAG, DRAG_POLL_MS, None) } == 0 {
            release_local_capture();
            return;
        }
        let _ = monitor_leave(hwnd);
        DRAG.with(|slot| *slot.borrow_mut() = Some(slide));
        preview_wake();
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
        let mut point = POINT::default();
        let cursor = unsafe { GetCursorPos(&mut point) }.is_ok().then_some(point);
        let (x, y) = hit_test_point(cursor, lparam);
        return nchit(x, y);
    }
    if msg == WM_LBUTTONDOWN {
        let (x, y) = signed_point(lparam);
        on_primary_click(x, y);
        return LRESULT(0);
    }
    if msg == WM_MOUSEMOVE {
        let (x, y) = signed_point(lparam);
        illuminate(Some(x));
        motion(x, y, wparam.0 & 1 != 0);
        return LRESULT(0);
    }
    if msg == WM_LBUTTONUP {
        let (x, y) = signed_point(lparam);
        finish_slide(x, y);
        return LRESULT(0);
    }
    if msg == WM_PREVIEW {
        PREVIEW_POSTED.with(|posted| posted.set(false));
        let _ = with_presenter(|p| {
            if p.on_screen && !p.hiding {
                let now = ticks();
                if !p.redraw(now) {
                    p.hide_now();
                } else {
                    p.sync_timer(now);
                }
            }
        });
        return LRESULT(0);
    }
    if msg == WM_APP_BACKDROP_DIRTY {
        on_backdrop_dirty();
        return LRESULT(0);
    }
    if msg == WM_APP_EDIT_CUE {
        CUE_POSTED.store(false, Ordering::Release);
        let req = CUE_PENDING.lock().ok().and_then(|mut slot| slot.take());
        if let Some(req) = req {
            on_edit_cue_request(req);
        }
        return LRESULT(0);
    }
    if msg == WM_TIMER && wparam.0 == TIMER_CUE {
        on_cue_tick();
        return LRESULT(0);
    }
    if msg == WM_TIMER && wparam.0 == TIMER_BACKDROP {
        on_backdrop_tick();
        return LRESULT(0);
    }
    if msg == WM_MOUSELEAVE_LOCAL || (msg == WM_TIMER && wparam.0 == TIMER_DRAG) {
        if msg==WM_MOUSELEAVE_LOCAL {illuminate(None);}
        poll_drag(hwnd);
        return LRESULT(0);
    }
    if msg == WM_CANCELMODE || msg == WM_CAPTURECHANGED
        || (msg == WM_SETTINGCHANGE && wparam.0 == SPI_SETMOUSEBUTTONSWAP.0 as usize)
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
    fn power_and_session_events_invalidate_only_on_transitions() {
        for w in [0x0004usize, 0x0006, 0x0007, 0x0012] {
            assert!(session_event_invalidates(WM_POWERBROADCAST_RAW, w));
        }
        for w in [0usize, 0x0005, 0x0010, 0x8013] {
            assert!(!session_event_invalidates(WM_POWERBROADCAST_RAW, w));
        }
        for w in [1usize, 2, 3, 4, 7, 8] {
            assert!(session_event_invalidates(WM_WTSSESSION_CHANGE_RAW, w));
        }
        for w in [0usize, 5, 6, 9, 0x100] {
            assert!(!session_event_invalidates(WM_WTSSESSION_CHANGE_RAW, w));
        }
        assert!(!session_event_invalidates(WM_DISPLAYCHANGE, 7));
        assert!(!session_event_invalidates(WM_DPICHANGED, 7));
    }

    #[test]
    fn resolve_averages_all_four_premultiplied_samples_per_pixel() {
        let mut dst = [0; 16];
        let mut src = [0; 64];
        src[0..4].copy_from_slice(&[10, 30, 55, 63]);
        src[20..24].copy_from_slice(&[2, 10, 21, 61]);
        src[12..16].copy_from_slice(&[0, 0, 255, 255]);
        src[48..52].copy_from_slice(&[255, 0, 0, 255]);
        resolve_2x(&src, &mut dst, 2);
        assert_eq!(dst, [3, 10, 19, 31, 0, 0, 64, 64, 64, 0, 0, 64, 0, 0, 0, 0]);
    }

    #[test]
    fn small_displays_get_dense_sampling_with_bounded_scratch() {
        for (w, h) in [(157,64), (201,80), (236,96)] {
            assert_eq!(sample_factor(w,h,h/2), 2);
        }
        assert_eq!(sample_factor(313,128,64), 1);
        assert_eq!(sample_factor(512,64,32), 2);
        assert_eq!(sample_factor(513,64,32), 1);
    }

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
    fn verified_cue_slot_stays_inside_pill_outside_label_hits_and_capsule_track() {
        for dpi in [96, 144, 240] {
            let m = frame_metrics(dpi);
            let widths = [20, 30, 25];
            let plain = layout_body(&widths, &m);
            let cue_text_w = 54;
            let body = layout_body_cue(&widths, &m, Some(cue_text_w));
            assert_eq!(plain.cue, None);
            assert_eq!(plain.label_w, plain.body_w);
            assert_eq!(body.label_w, plain.body_w);
            assert_eq!(body.segs, plain.segs);
            let slot = body.cue.expect("cue slot must exist");
            assert_eq!(
                slot,
                edit_guard::cue_geometry(
                    plain.body_w - m.inset,
                    m.inset,
                    m.gap,
                    cue_text_w,
                    edit_guard::cue_pad_x(m.pad_x),
                )
            );
            assert!(slot.cue_x >= body.label_w);
            assert_eq!(body.body_w, slot.body_w);
            let (pill, hits) = hit_ranges(m.shadow_pad, m.shadow_pad, &body, m.gap);
            assert_eq!(pill.w, body.body_w);
            assert_eq!(hits.last().unwrap().x1, m.shadow_pad + body.label_w);
            let mid_y = pill.y + pill.h / 2;
            let cue_x = m.shadow_pad + slot.cue_x;
            assert_eq!(pill_geom::hit_segment(cue_x, mid_y, pill, &hits), None);
            assert_eq!(
                pill_geom::hit_segment(cue_x + slot.cue_w - 1, mid_y, pill, &hits),
                None
            );
            let last_seg = body.segs.last().unwrap();
            let label_x = m.shadow_pad + last_seg.x + last_seg.w / 2;
            assert_eq!(
                pill_geom::hit_segment(label_x, mid_y, pill, &hits),
                Some(last_seg.index)
            );
            assert_eq!(pill_geom::painted_segment(cue_x, mid_y, pill, &hits), None);
            // The active capsule is clamped inside the label track and never
            // reaches the cue slot.
            let track = Track {
                left: f64::from(m.shadow_pad + m.inset),
                right: f64::from(m.shadow_pad + body.label_w - m.inset),
            };
            assert!(track.right < f64::from(cue_x));
            let clamped = track.clamp(CapsulePose {
                center: 100_000.0,
                width: 40.0,
            });
            assert!(clamped.center + clamped.width * 0.5 <= track.right + 1e-9);
        }
        // Without a cue the layout is byte-identical to the pre-cue layout.
        let m = frame_metrics(96);
        let a = layout_body(&[20, 20], &m);
        let b = layout_body_cue(&[20, 20], &m, None);
        assert_eq!(a.body_w, b.body_w);
        assert_eq!(a.label_w, b.label_w);
        assert_eq!(a.segs, b.segs);
        assert_eq!(a.cue, b.cue);
    }

    #[test]
    fn cue_state_machine_in_present_is_one_shot_and_never_activates() {
        use crate::edit_guard::{CueAdmit, CueGate, CueIgnore, CueKind, CueRequest, CueState, CUE_TTL_MS};
        let req = CueRequest { serial: 4, root: 10, input: 11, target_low: 0x0419, kind: CueKind::EnToRu };
        let good = CueGate { auto_enabled: true, automatic: true, text_verified: true, layout_confirmed: true, current: true };
        let mut state = CueState::new();
        assert_eq!(state.admit(req, good, 1_000), CueAdmit::Show);
        assert_eq!(state.admit(req, good, 1_100), CueAdmit::Ignore(CueIgnore::Duplicate));
        let step = state.invalidate_if(1_200, true);
        assert!(!step.changed && step.visible && !step.activate_window);
        let expired = state.expire(1_000 + CUE_TTL_MS);
        assert!(expired.changed && !expired.visible && expired.deadline.is_none() && !expired.activate_window);
        assert!(state.active().is_none());
        assert_eq!(
            state.admit(req, CueGate { automatic: false, ..good }, 2_000),
            CueAdmit::Ignore(CueIgnore::Manual)
        );
        assert!(state.active().is_none());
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
            request_hkls: vec![Some(10), Some(20), None],
            capsule: CapsulePose { center: 35.0, width: 40.0 }, track: Track { left: 15.0, right: 147.0 } };
        let begin = || Slide::begin(&frame, Some(a), 30, 28, 100).unwrap();
        assert!(Slide::begin(&frame, Some(a), 70, 28, 100).is_none()); // ordinary inactive click
        assert_eq!(frame.switch_for(Some(a), 70, 28), Some((a, 20)));
        assert!(frame.switch_for(Some(a), 30, 28).is_none());
        let mut gesture = begin();
        assert!(!gesture.follow(30, 100)); // preserve the exact painted grab offset
        assert!(gesture.follow(31, 116));
        assert_eq!(gesture.pose.center, 36.0);
        assert!(gesture.follow(32, 132)); // subsegment motion is continuous
        assert_eq!(gesture.pose.center, 37.0);
        assert!(gesture.follow(-20, 148));
        assert_eq!(gesture.pose.left(), frame.track.left);
        assert!(gesture.follow(150, 164));
        assert_eq!(gesture.pose.left() + gesture.pose.width, frame.track.right);
        assert!(gesture.follow(70, 180));
        let repainted = HitSnap { capsule: gesture.pose, ..frame.clone() };
        assert_eq!(gesture.destination(&repainted, Some(a), 70, 28), Some(1));
        assert_eq!(frame.active, 0); // untouched until button-up
        let mut gesture = Some(gesture);
        let mut finish = || gesture.take().and_then(|s| s.finish(&repainted, Some(a), 70, 28));
        assert_eq!(finish(), Some((a, 20)));
        assert_eq!(finish(), None);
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
        assert!(Slide::begin(&unknown, Some(a), 125, 28, 100).is_none());
    }

    #[test]
    fn both_extreme_painted_pixels_complete_one_local_request_and_ignore_the_shadow() {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, PeekMessageW, HWND_MESSAGE,
            MSG, PM_REMOVE, WINDOW_STYLE, WINDOW_EX_STYLE, WM_INPUTLANGCHANGEREQUEST};
        let owner = FocusOwner { hwnd: 8, epoch: 5 };
        let m = frame_metrics(96);
        let body = layout_body(&[20, 20, 20], &m);
        let (pill, segs) = hit_ranges(m.shadow_pad, m.shadow_pad, &body, m.gap);
        let left = pill.x;
        let right = pill.x + pill.w - 1;
        let y = pill.y + pill.h / 2 - 3;
        let en = 0x04090409;
        let kz = 0x043f043f;
        let receiver = unsafe {
            let instance = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap().0);
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0),
                0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None).unwrap()
        };
        for (active, x_from, x_to, requested) in [(0, left + 20, right, kz), (2, right - 20, left, en)] {
            let (x, width) = capsule_target(&body, active, m.shadow_pad);
            let frame = HitSnap { owner, origin_x: 0, origin_y: 0, pill, segs: segs.clone(), active,
                request_hkls: vec![Some(en), Some(0x04190419), Some(kz)],
                capsule: CapsulePose::from_edges(x, width),
                track: Track { left: f64::from(pill.x + m.inset), right: f64::from(pill.x + pill.w - m.inset) } };
            let mut slide = Slide::begin(&frame, Some(owner), x_from, y, 100).unwrap();
            assert!(slide.follow(x_to, 130));
            let visible = HitSnap { capsule: slide.pose, ..frame.clone() };
            let outside_x = if active == 0 { right + 900 } else { left - 900 };
            let corner_x = if active == 0 { right } else { left };
            assert_eq!(slide.region(&visible, Some(owner), corner_x, pill.y), Some(DragRegion::Corner));
            assert_eq!(slide.destination(&visible, Some(owner), corner_x, pill.y), None);
            assert_eq!(slide.step(Some(DragRegion::Corner), Some(true), true, 131), DragStep::Continue);
            assert_eq!(slide.step(Some(DragRegion::Corner), Some(false), true, 132), DragStep::Cancel);
            let expected_edge = if active == 0 { Edge::Last } else { Edge::First };
            assert_eq!(slide.region(&visible, Some(owner), outside_x, y), Some(DragRegion::Edge(expected_edge)));
            assert_eq!(slide.region(&visible, None, outside_x, y), None);
            for outside_y in [pill.y - pill.h, pill.y + pill.h * 2] {
                assert_eq!(slide.destination(&visible, Some(owner), outside_x, outside_y), None);
            }
            assert_eq!(slide.destination(&visible, Some(owner), outside_x, y), Some(if active == 0 { 2 } else { 0 }));
            let region = slide.region(&visible, Some(owner), outside_x, y);
            assert_eq!(slide.step(region, Some(false), true, 132), DragStep::Cancel); // no invented hold
            assert_eq!(slide.step(region, Some(true), false, 134), DragStep::Continue); // native preview
            assert_eq!(slide.step(region, Some(false), true, 135), DragStep::Cancel); // no verified async hold
            assert_eq!(slide.step(region, Some(true), true, 136), DragStep::Continue); // crossing never commits
            assert_eq!(slide.step(region, Some(false), true, 138), DragStep::Release);
            let opposite = if active == 0 { Edge::First } else { Edge::Last };
            assert_eq!(slide.step(Some(DragRegion::Edge(opposite)), Some(false), true, 138), DragStep::Cancel);
            assert_eq!(slide.step(None, Some(false), true, 138), DragStep::Cancel);
            assert_eq!(slide.step(region, None, true, 138), DragStep::Cancel); // inactive/unavailable desktop
            assert_eq!(slide.step(region, Some(false), true, 100 + DRAG_CUTOFF_MS), DragStep::Cancel);
            slide.down_message = Some((ticks() as u32).wrapping_sub(50));
            let paint_point = |x: i32, y: i32| LPARAM(((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize);
            slide.input = Some(InputTarget { focus: 5, thread: 11 });
            assert!(slide.owns_input(slide.input));
            assert!(!slide.owns_input(None));
            assert!(!slide.owns_input(Some(InputTarget { focus: 5, thread: 12 })));
            assert!(!slide.owns_input(Some(InputTarget { focus: 7, thread: 11 })));
            let mut msg = MSG::default();
            let next = || peek_primary_button(receiver);
            let preserves = |msg: Option<&MSG>| is_pending_local_up(&slide, &visible, Some(owner), receiver, true, msg);
            assert!(!preserves(next().as_ref())); // no up: never park a gesture
            unsafe {
                PostMessageW(Some(receiver), WM_LBUTTONUP, WPARAM(0), paint_point(x_from, pill.y - pill.h)).unwrap();
            }
            assert!(!preserves(next().as_ref())); // genuine vertical abandon
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), WM_LBUTTONUP, WM_LBUTTONUP, PM_REMOVE) }.as_bool());
            unsafe {
                PostMessageW(Some(receiver), WM_LBUTTONDOWN, WPARAM(1), paint_point(x_to, y)).unwrap();
                PostMessageW(Some(receiver), WM_LBUTTONUP, WPARAM(0), paint_point(x_to, y)).unwrap();
            }
            assert!(!preserves(next().as_ref())); // never skip a newer press
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), WM_LBUTTONDOWN, WM_LBUTTONDOWN, PM_REMOVE) }.as_bool());
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), WM_LBUTTONUP, WM_LBUTTONUP, PM_REMOVE) }.as_bool());
            unsafe {
                PostMessageW(Some(receiver), WM_MOUSELEAVE_LOCAL, WPARAM(0), LPARAM(0)).unwrap();
                PostMessageW(Some(receiver), WM_LBUTTONUP, WPARAM(0), paint_point(outside_x, pill.y + pill.h * 4)).unwrap();
            }
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), 0, 0, PM_REMOVE) }.as_bool());
            assert_eq!(msg.message, WM_MOUSELEAVE_LOCAL);
            let queued = next().expect("leave can be dequeued before the actual button-up");
            assert!(preserves(Some(&queued))); // even if the physical switch is already up
            assert!(!is_pending_local_up(&slide, &visible, Some(owner), receiver, false, Some(&queued)));
            let corner = MSG { lParam: paint_point(corner_x, pill.y), ..queued };
            assert!(!preserves(Some(&corner)));
            let older = MSG { time: slide.down_message.unwrap().wrapping_sub(1), ..queued };
            assert!(!preserves(Some(&older)));
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), WM_LBUTTONUP, WM_LBUTTONUP, PM_REMOVE) }.as_bool());
            let (release_x, release_y) = signed_point(msg.lParam);
            let mut held = Some(slide);
            let mut release = || held.take().and_then(|s| s.finish(&visible, Some(owner), release_x, release_y));
            let (authorized, hkl) = release().expect("actual painted extreme pixel commits");
            assert_eq!((authorized, hkl), (owner, requested));
            // Win32 delivery is real, but this message-only fixture never
            // dispatches the request or changes a system/application HKL.
            unsafe { PostMessageW(Some(receiver), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl)).unwrap() };
            assert_eq!(release(), None); // e.g. native up following fallback, or a duplicate up
            let mut msg = MSG::default();
            assert!(unsafe { PeekMessageW(&mut msg, Some(receiver), WM_INPUTLANGCHANGEREQUEST,
                WM_INPUTLANGCHANGEREQUEST, PM_REMOVE) }.as_bool());
            assert_eq!((msg.hwnd, msg.lParam.0), (receiver, requested));
            assert!(!unsafe { PeekMessageW(&mut msg, Some(receiver), WM_INPUTLANGCHANGEREQUEST,
                WM_INPUTLANGCHANGEREQUEST, PM_REMOVE) }.as_bool());
        }
        unsafe { DestroyWindow(receiver).unwrap(); }
    }

    #[test]
    fn directional_overrun_keeps_the_end_through_vertical_motion_but_never_latches_a_vertical_drag() {
        let owner = FocusOwner { hwnd: 8, epoch: 6 };
        let m = frame_metrics(96);
        let body = layout_body(&[20, 20, 20], &m);
        let (pill, segs) = hit_ranges(m.shadow_pad, m.shadow_pad, &body, m.gap);
        let left = pill.x;
        let right = left + pill.w;
        let bottom = pill.y + pill.h;
        let middle = pill.y + pill.h / 2;
        for (active, start_x, side, x_out, x_approach, x_gutter, x_back, expected) in [
            (0, left + 20, Edge::Last, right + 60, right - 2, right - 6, right - 20, 3),
            (2, right - 20, Edge::First, left - 60, left + 2, left + 6, left + 20, 1),
        ] {
            let (cap_x, width) = capsule_target(&body, active, m.shadow_pad);
            let frame = HitSnap { owner, origin_x: 0, origin_y: 0, pill, segs: segs.clone(), active,
                request_hkls: vec![Some(1), Some(2), Some(3)], capsule: CapsulePose::from_edges(cap_x, width),
                track: Track { left: f64::from(left + m.inset), right: f64::from(right - m.inset) } };
            let begin = || Slide::begin(&frame, Some(owner), start_x, middle, 100).unwrap();
            let lower = bottom + 150;
            assert_eq!(begin().region(&frame, Some(owner), start_x, bottom + 1), None);
            assert_eq!(begin().region(&frame, Some(owner), x_out, lower), None);
            assert!(begin().finish(&frame, Some(owner), start_x, lower).is_none());
            assert!(begin().finish(&frame, Some(owner), x_out, lower).is_none());
            let mut slide = begin();
            let near = slide.region(&frame, Some(owner), x_approach, bottom + 5);
            assert_eq!(near, Some(DragRegion::Approach));
            assert_eq!(slide.step(near, Some(true), true, 116), DragStep::Continue);
            assert!(slide.destination(&frame, Some(owner), x_approach, bottom + 5).is_none());
            let diagonal = slide.region(&frame, Some(owner), x_out, bottom + 7);
            assert_eq!(diagonal, Some(DragRegion::Edge(side))); // first side sample can be slightly low
            assert_eq!(slide.step(diagonal, Some(true), true, 132), DragStep::Continue);
            assert!(slide.follow_region(diagonal, x_out, bottom + 7, 132));
            let deep = slide.region(&frame, Some(owner), x_out, lower);
            assert_eq!(deep, Some(DragRegion::Edge(side)));
            assert_eq!(slide.region(&frame, Some(owner), x_out, pill.y - 150), deep);
            assert_eq!(slide.region(&frame, Some(owner), x_gutter, lower), deep);
            assert_eq!(slide.region(&frame, Some(owner), x_back, lower), None);
            assert_eq!(slide.region(&frame, None, x_out, lower), None);
            assert!(!slide.follow_region(deep, x_gutter, lower, 148)); // preserve the already painted edge pose
            let (painted_first, painted_last) = (slide.pose.left(), slide.pose.left() + slide.pose.width);
            match side {
                Edge::First => assert_eq!(painted_first, frame.track.left),
                Edge::Last => assert_eq!(painted_last, frame.track.right),
            }
            assert_eq!(slide.step(deep, Some(false), true, 164), DragStep::Release);
            let mut drag = Some(slide);
            let mut release = || drag.take().and_then(|g| g.finish(&frame, Some(owner), x_out, lower));
            assert_eq!(release(), Some((owner, expected)));
            assert_eq!(release(), None);

            let mut reentry = begin();
            let straight = reentry.region(&frame, Some(owner), x_out, middle);
            assert_eq!(reentry.step(straight, Some(true), true, 116), DragStep::Continue);
            let inside = reentry.region(&frame, Some(owner), (left + right) / 2, middle);
            assert_eq!(inside, Some(DragRegion::Segment(1)));
            assert_eq!(reentry.step(inside, Some(true), true, 132), DragStep::Continue);
            assert_eq!(reentry.region(&frame, Some(owner), x_out, lower), None); // latch cleared
            assert_eq!(reentry.finish(&frame, Some(owner), (left + right) / 2, middle), Some((owner, 2)));
        }
    }

    #[test]
    fn captured_primary_never_rebases_or_reads_a_different_desktop() {
        let owner = FocusOwner { hwnd: 8, epoch: 5 };
        let m = frame_metrics(96);
        let body = layout_body(&[20, 20], &m);
        let (pill, segs) = hit_ranges(m.shadow_pad, m.shadow_pad, &body, m.gap);
        let (x, width) = capsule_target(&body, 0, m.shadow_pad);
        let frame = HitSnap { owner, origin_x: 0, origin_y: 0, pill, segs, active: 0,
            request_hkls: vec![Some(1), Some(2)], capsule: CapsulePose::from_edges(x, width),
            track: Track { left: f64::from(pill.x + m.inset), right: f64::from(pill.x + pill.w - m.inset) } };
        let input = InputTarget { focus: 9, thread: 10 };
        let desktop = 21;
        for (starts_swapped, physical) in [(false, VK_LBUTTON), (true, VK_RBUTTON)] {
            let mut slide = Slide::begin(&frame, Some(owner), pill.x + 20, pill.y + 15, 100).unwrap();
            slide.primary = button_for_mapping(starts_swapped);
            slide.desktop = Some(desktop);
            slide.input = Some(input);
            let correct = slide.sampling_scope(input, desktop, button_for_mapping(starts_swapped)).unwrap();
            assert_eq!(correct.primary, physical); // a valid swapped-at-start gesture still reads Right
            let held = Some(DragRegion::Edge(Edge::Last));
            assert_eq!(slide.step(held, Some(true), true, 116), DragStep::Continue);
            let during_swap = button_for_mapping(!starts_swapped);
            assert!(!slide.same_primary(during_swap)); // native-up path must also reject
            let refused_sample = slide.sampling_scope(input, desktop, during_swap).map(|_| false);
            assert_eq!(refused_sample, None); // the now-primary idle button isn't a release
            assert_eq!(slide.step(held, refused_sample, true, 132), DragStep::Cancel);
            assert!(slide.sampling_scope(input, desktop + 1, slide.primary).is_none());
            assert!(slide.sampling_scope(InputTarget { thread: 12, ..input }, desktop, slide.primary).is_none());
        }
    }

    #[test]
    fn spring_starts_at_the_painted_pose_with_velocity_and_returns_once() {
        let from = CapsulePose { center: 27.0, width: 40.0 };
        let to = CapsulePose { center: 83.0, width: 46.0 };
        let start = 1_000;
        let s = CapsuleSpring::settle(from, to, 0.27, start, 7.0, true);
        assert_eq!(s.sample(start), (from, 0.27));
        let one_ms = s.sample(start + 1).0;
        assert!((one_ms.center - from.center - 0.27).abs() < 0.02);
        let peak_time = start + SPRING_APPROACH_MS;
        let (peak, speed) = s.sample(peak_time);
        assert!(peak.center > to.center && peak.center <= to.center + 7.0);
        assert_eq!(speed, 0.0);
        for offset in 1..=SPRING_RETURN_MS {
            let previous = s.sample(peak_time + offset - 1).0.center;
            let pose = s.sample(peak_time + offset).0;
            assert!(pose.center <= previous + 1e-9 && pose.center >= to.center);
            assert!(pose.width >= from.width && pose.width <= to.width);
        }
        assert!(!s.arrived(peak_time));
        assert!(s.arrived(peak_time + SPRING_RETURN_MS));
        assert_eq!(s.sample(peak_time + SPRING_RETURN_MS), (to, 0.0));
        let cancel = CapsuleSpring::settle(peak, from, 0.0, peak_time, 7.0, true);
        assert_eq!(cancel.sample(peak_time).0, peak);
        assert_eq!(cancel.sample(peak_time + SPRING_APPROACH_MS + SPRING_RETURN_MS).0, from);
        let reduced = CapsuleSpring::settle(from, to, 0.27, start, 7.0, false);
        assert!(reduced.arrived(start));
        assert_eq!(reduced.sample(start), (to, 0.0));
    }

    #[test]
    fn direct2d_replay_renders_pointer_intermediate_and_respects_the_exact_lift_frame() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap(); }
        struct Com;
        impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
        let _com = Com;
        let mut p = Presenter::open();
        p.palette=Palette::preset(false,0);
        p.labels = vec![
            PillLabel { text: "EN".into(), request_hkl: Some(1) },
            PillLabel { text: "RU".into(), request_hkl: Some(2) },
        ];
        let metrics = p.metrics;
        p.layout = layout_body(&[20, 20], &metrics);
        assert!(p.ensure_format(metrics.font_px));
        let pad = metrics.shadow_pad;
        let w = p.layout.body_w + pad * 2;
        let h = p.layout.body_h + pad * 2;
        let (left, width) = capsule_target(&p.layout, 0, pad);
        let a = CapsulePose::from_edges(left, width);
        let b = CapsulePose { center: a.center + 18.0, width: a.width };
        let y = (pad + p.layout.capsule_y + 3) as usize;
        let probe = |v: &[u8], x: usize| {
            let offset=(y*w as usize+x)*4;
            v[offset] as i32 - v[offset+2] as i32 > 65
        };
        let surface = p.render_pixels(w,h,a.left() as f32,a.width as f32).unwrap();
        let (pill, segs) = hit_ranges(pad, pad, &p.layout, metrics.gap);
        let edge_y = pill.y + pill.h / 2 - 3;
        for (edge_x, end) in [(pill.x, 0), (pill.x + pill.w - 1, 1)] {
            let alpha = |x: i32, y: i32| surface[((y * w + x) * 4 + 3) as usize];
            assert!(alpha(edge_x, edge_y) >= 128, "endpoint must be an actual painted pixel");
            assert_eq!(pill_geom::painted_segment(edge_x, edge_y, pill, &segs), Some(end));
            assert!(alpha(edge_x, pill.y) < 128, "rounded corner is not interior");
            assert_eq!(pill_geom::painted_segment(edge_x, pill.y, pill, &segs), None);
        }
        let one = p.render_pixels(w, h, a.left() as f32, a.width as f32).unwrap();
        let two = p.render_pixels(w, h, b.left() as f32, b.width as f32).unwrap();
        let x_old = (a.center - 10.0) as usize;
        let x_new = (b.center + 7.0) as usize;
        assert!(probe(&one, x_old) && !probe(&two, x_old));
        assert!(!probe(&one, x_new) && probe(&two, x_new));
        let (right, width) = capsule_target(&p.layout, 1, pad);
        let to = CapsulePose::from_edges(right, width);
        let settle = CapsuleSpring::settle(b, to, 0.12, 100, 7.0, true);
        let lift_pose = settle.sample(100).0;
        let lift_frame = p.render_pixels(w, h, lift_pose.left() as f32, lift_pose.width as f32).unwrap();
        assert_eq!(two, lift_frame); // no pixel jump at button-up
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
                capsule: CapsulePose::default(), track: Track::default(),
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
        assert_eq!(SHOW_MS, 165);
        assert_eq!(HIDE_MS, 115);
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
        assert!((at - pill_geom::ease_out_cubic(70.0 / SHOW_MS as f64)).abs() < 1e-9);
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
        let mut px = [10u8, 20, 30, 40];
        scale_premul(&mut px, 0.5);
        assert_eq!(px, [5, 10, 15, 20]);
        let mut rows = [1u8, 1, 1, 1, 2, 2, 2, 2];
        shift_rows(&mut rows, 4, 2, 1);
        assert_eq!(rows, [0, 0, 0, 0, 1, 1, 1, 1]);
    }

    #[test]
    fn sticky_side_tracks_flips_and_snaps_vertical_motion() {
        let dpi = 96;
        let input = pill_geom::PlaceInput {
            anchor: Rect { x: 500, y: 70, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: frame_metrics(dpi).shadow_pad,
            work: Rect { x: 4, y: 4, w: 1912, h: 1032 },
            gap: pill_geom::px(8, dpi),
        };
        let fresh = pill_geom::place_sticky(&input, None, pill_geom::px(4, dpi));
        assert_eq!(fresh.side, pill_geom::Side::Above);
        let sticky = pill_geom::place_sticky(&input, Some(pill_geom::Side::Below), pill_geom::px(4, dpi));
        assert_eq!(sticky.side, pill_geom::Side::Below);
        assert_eq!((sticky.x, sticky.y), (fresh.x, 80));

        let mut side = None;
        assert!(!update_side(&mut side, pill_geom::Side::Above));
        assert_eq!(side, Some(pill_geom::Side::Above));
        assert!(!update_side(&mut side, pill_geom::Side::Above));
        assert!(update_side(&mut side, pill_geom::Side::Below));
        assert_eq!(side, Some(pill_geom::Side::Below));
        assert!(update_side(&mut side, pill_geom::Side::Above));
        side = None;
        assert!(!update_side(&mut side, pill_geom::Side::Below));

        // 65 px is below the normal 80 px ease threshold, but a side flip
        // still snaps vertical motion while horizontal stays eased.
        assert_eq!(motion_snap(65.0, 96, false), (false, false));
        assert_eq!(motion_snap(65.0, 96, true), (false, true));
        assert_eq!(motion_snap(80.0, 96, false), (true, true));
        assert_eq!(motion_snap(119.0, 144, false), (false, false));
        assert_eq!(motion_snap(119.0, 144, true), (false, true));
        assert_eq!(motion_snap(120.0, 144, false), (true, true));
    }

    #[test]
    fn monitor_work_rejects_degenerate_rectangles() {
        let normal = windows::Win32::Foundation::RECT {
            left: 0, top: 0, right: 1920, bottom: 1040,
        };
        assert_eq!(
            work_from_monitor(normal, 4),
            Some(Rect { x: 4, y: 4, w: 1912, h: 1032 })
        );
        let negative = windows::Win32::Foundation::RECT {
            left: -1920, top: -1080, right: 0, bottom: 0,
        };
        assert_eq!(
            work_from_monitor(negative, 8),
            Some(Rect { x: -1912, y: -1072, w: 1904, h: 1064 })
        );
        let empty = windows::Win32::Foundation::RECT {
            left: 10, top: 10, right: 10, bottom: 20,
        };
        assert_eq!(work_from_monitor(empty, 4), None);
        let inverted = windows::Win32::Foundation::RECT {
            left: 100, top: 0, right: 50, bottom: 100,
        };
        assert_eq!(work_from_monitor(inverted, 0), None);
        let tiny = windows::Win32::Foundation::RECT {
            left: 0, top: 0, right: 8, bottom: 100,
        };
        assert_eq!(work_from_monitor(tiny, 4), None);
        let full = windows::Win32::Foundation::RECT {
            left: i32::MIN, top: 0, right: i32::MAX, bottom: 10,
        };
        assert_eq!(work_from_monitor(full, 0), None);
    }

    #[test]
    fn display_change_requires_matching_live_owner() {
        let a = FocusOwner { hwnd: 8, epoch: 3 };
        let b = FocusOwner { hwnd: 9, epoch: 4 };
        assert!(display_placement_valid(true, Some(a), Some(a), Some(a), true));
        assert!(!display_placement_valid(false, Some(a), Some(a), Some(a), true));
        assert!(!display_placement_valid(true, None, Some(a), Some(a), true));
        assert!(!display_placement_valid(true, Some(a), Some(a), Some(b), true));
        assert!(!display_placement_valid(true, Some(a), Some(a), None, true));
        assert!(!display_placement_valid(true, Some(a), Some(b), Some(a), true));
        assert!(!display_placement_valid(true, Some(a), Some(a), Some(a), false));
    }

    #[test]
    fn nchittest_prefers_32_bit_cursor_with_16_bit_fallback() {
        let packed = LPARAM((0x0102u32 | (0x0304u32 << 16)) as isize);
        let cursor = POINT { x: 40_000, y: -40_000 };
        assert_eq!(hit_test_point(Some(cursor), packed), (40_000, -40_000));
        assert_eq!(hit_test_point(None, packed), (0x0102, 0x0304));
        let negative = POINT { x: -35_000, y: 33_000 };
        assert_eq!(hit_test_point(Some(negative), packed), (-35_000, 33_000));
    }

    #[test]
    fn hidden_and_failed_placement_clear_pending_anchor_and_side() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _com = Com;
        let mut p = Presenter::open();
        let owner = FocusOwner { hwnd: 8, epoch: 3 };
        p.labels = vec![PillLabel { text: "EN".into(), request_hkl: Some(1) }];
        p.labels_owner = Some(owner);
        p.active = 0;

        // hide() on a not-yet-visible pill cancels a pending show_at.
        p.anchor_owner = Some(owner);
        p.pending_show = true;
        p.last_side = Some(pill_geom::Side::Above);
        p.side_flipped = true;
        p.begin_hide();
        assert!(p.anchor_owner.is_none());
        assert!(!p.pending_show);
        assert!(p.last_side.is_none());
        assert!(!p.side_flipped);

        // An actual hide clears stale anchors, side memory and placement state.
        p.anchor_owner = Some(owner);
        p.pending_show = true;
        p.last_side = Some(pill_geom::Side::Below);
        p.side_flipped = true;
        p.placed_owner = Some(owner);
        p.last_center = Some((10.0, 20.0));
        p.hide_now();
        assert!(p.anchor_owner.is_none());
        assert!(!p.pending_show);
        assert!(p.last_side.is_none());
        assert!(!p.side_flipped);
        assert!(p.placed_owner.is_none());
        assert!(p.last_center.is_none());

        // A stale visible pill with an owner mismatch hides instead of
        // keeping ghost pixels.
        p.anchor_owner = Some(owner);
        p.labels_owner = Some(FocusOwner { hwnd: 9, epoch: 4 });
        p.pending_show = true;
        p.on_screen = true;
        p.place_current(false, false);
        assert!(p.anchor_owner.is_none());
        assert!(!p.pending_show);
        assert!(!p.on_screen);
        assert!(p.placed_owner.is_none());

        // A layout_now failure in place_current also hides/clears all state.
        p.labels_owner = Some(owner);
        p.anchor_owner = Some(owner);
        p.active = 9; // not labels_ready -> layout_now fails
        p.pending_show = true;
        p.last_side = Some(pill_geom::Side::Above);
        p.side_flipped = true;
        p.on_screen = false;
        p.place_current(true, false);
        assert!(p.anchor_owner.is_none());
        assert!(!p.pending_show);
        assert!(p.last_side.is_none());
        assert!(!p.side_flipped);
        assert!(p.placed_owner.is_none());
        assert!(!p.on_screen);
    }

    #[test]
    fn backdrop_timer_failure_drops_frame_and_hides_if_redraw_fails() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _com = Com;
        let mut p = Presenter::open();
        p.backdrop.synthetic(160, 64, true);
        p.last_frame = Some((CapsulePose::default(), Motion::default()));
        p.backdrop_deadline = Some(1_480);
        p.on_screen = false;
        p.on_backdrop_timer_failure();
        assert!(p.backdrop.frame().is_none());
        assert!(p.backdrop_deadline.is_none());
        assert!(p.last_frame.is_none());

        // With a visible pill whose live redraw fails, hide instead of
        // freezing the dropped frame's pixels on screen.
        p.backdrop.synthetic(160, 64, true);
        p.backdrop_deadline = Some(1_480);
        p.on_screen = true;
        p.placed_owner = None;
        p.on_backdrop_timer_failure();
        assert!(p.backdrop.frame().is_none());
        assert!(p.backdrop_deadline.is_none());
        assert!(!p.on_screen);
        assert!(p.placed_owner.is_none());
    }

    #[test]
    fn optical_shadow_fades_to_zero_at_bitmap_edges() {
        let mut v=vec![0;160*64*4];
        Lens{w:160,h:64,pad:16,height:32,center:37.,width:36.,cap_h:26.,
            palette:Palette::preset(true,0),motion:Motion::default()}.draw(&mut v,&vec![0;128*32], None);
        assert!(v.chunks_exact(4).all(|px|px[..3].iter().all(|c|*c<=px[3])));
        assert_eq!(v[3],0);
        assert!(v[(50*160+80)*4+3]>0);
        assert_eq!(v[(63*160+80)*4+3],0);
    }

    #[test]
    fn backdrop_timer_wait_is_bounded_and_one_shot() {
        assert_eq!(backdrop_timer_ms(1_480, 1_000), 480);
        assert_eq!(backdrop_timer_ms(1_480, 1_480), 1);
        assert_eq!(backdrop_timer_ms(1_480, 2_000), 1);
        assert_eq!(backdrop_timer_ms(u64::MAX, 0), u32::MAX);
        assert_eq!(TIMER_BACKDROP, 2);
        assert_ne!(TIMER_BACKDROP, TIMER_DRAG);
        assert_eq!(crate::backdrop::FRAME_FADE_TICK_MS, 32);
        // Hidden pills never arm the backdrop timer.
        assert_eq!(backdrop_timer_target(false, false, Some(1_384), Some(1_480)), None);
        // While animating, fade frames come from 16 ms animation redraws and
        // only the exact expiry boundary needs a backdrop wake.
        assert_eq!(backdrop_timer_target(true, true, Some(1_384), Some(1_480)), Some(1_480));
        // Settled: use the fade/expiry schedule.
        assert_eq!(backdrop_timer_target(true, false, Some(1_384), Some(1_480)), Some(1_384));
        assert_eq!(backdrop_timer_target(true, false, None, None), None);
        assert_eq!(backdrop_timer_target(true, true, None, None), None);
    }

    #[test]
    fn submitted_frame_suppression_tracks_geometry_surface_and_hit() {
        let last = SubmittedFrame {
            origin_x: 10,
            origin_y: 20,
            w: 160,
            h: 64,
            surface: 77,
            hit: 101,
        };
        assert!(same_submission(&last, 10, 20, 160, 64, 77));
        assert!(!same_submission(&last, 11, 20, 160, 64, 77));
        assert!(!same_submission(&last, 10, 21, 160, 64, 77));
        assert!(!same_submission(&last, 10, 20, 161, 64, 77));
        assert!(!same_submission(&last, 10, 20, 160, 65, 77));
        assert!(!same_submission(&last, 10, 20, 160, 64, 78));
        let a = FocusOwner { hwnd: 8, epoch: 3 };
        let m = frame_metrics(96);
        let body = layout_body(&[20, 20, 20], &m);
        let (pill, segs) = hit_ranges(m.shadow_pad, m.shadow_pad, &body, m.gap);
        let snap = HitSnap {
            owner: a,
            origin_x: 10,
            origin_y: 20,
            pill,
            segs,
            active: 0,
            request_hkls: vec![Some(1), Some(2), None],
            capsule: CapsulePose { center: 35.0, width: 40.0 },
            track: Track { left: 15.0, right: 147.0 },
        };
        let base = hit_digest(&snap);
        assert_ne!(base, 0);
        assert_ne!(base, HIDDEN_HIT);
        assert_eq!(base, hit_digest(&snap.clone()));
        let changes = [
            HitSnap { owner: FocusOwner { epoch: 4, ..a }, ..snap.clone() },
            HitSnap { origin_x: 11, ..snap.clone() },
            HitSnap { origin_y: 21, ..snap.clone() },
            HitSnap { active: 1, ..snap.clone() },
            HitSnap { request_hkls: vec![Some(1), Some(3), None], ..snap.clone() },
            HitSnap { capsule: CapsulePose { center: 36.0, ..snap.capsule }, ..snap.clone() },
            HitSnap { track: Track { left: 16.0, ..snap.track }, ..snap.clone() },
        ];
        for changed in changes {
            assert_ne!(base, hit_digest(&changed));
        }
    }
}

#[cfg(test)]
#[path = "render_proof.rs"]
mod render_proof;
