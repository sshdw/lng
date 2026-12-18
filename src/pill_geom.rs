//! Pure geometry and anchor-validation helpers for the focus pill.
//!
//! Everything in this module is independent of Win32 and UI Automation so it
//! can be exercised deterministically in unit tests.

// Several pure policy/jitter helpers are shared with the focus pipeline and
// unit tests; keep the API complete even when one binary path does not call it.
#![allow(dead_code)]

/// Plausibility envelope for screen coordinates. It accepts negative monitors
/// on the left/top of the virtual desktop (for example -2560) while rejecting
/// the -32000 sentinel of minimized windows and absurd provider coordinates.
pub const MIN_PLAUSIBLE_COORD: i32 = -16_384;
pub const MAX_PLAUSIBLE_COORD: i32 = 32_767;

pub const CARET_MAX_WIDTH: i32 = 64;
pub const CARET_MAX_HEIGHT: i32 = 256;
pub const ELEMENT_MAX_HEIGHT: i32 = 80;
/// Native caret rectangles are mapped into the input client rect with this
/// tolerance (physical pixels) to tolerate one-pixel rounding at the edges.
pub const HOST_TOLERANCE_PX: i32 = 2;
/// A worker result is stale if the caret moved after the query started.
pub const STALE_JOB_MS: u64 = 250;

pub const CONFIDENCE_NATIVE_CARET: u8 = 100;
pub const CONFIDENCE_SCINTILLA: u8 = 90;
pub const CONFIDENCE_UIA_CARET: u8 = 85;
pub const CONFIDENCE_UIA_ELEMENT: u8 = 60;
pub const CONFIDENCE_CURSOR: u8 = 20;
/// Anchors below this confidence must not reveal the pill.
pub const MIN_REVEAL_CONFIDENCE: u8 = 60;

pub fn px(logical: i32, dpi: u32) -> i32 {
    if logical <= 0 {
        return logical;
    }
    let scaled = (logical as i128) * (dpi as i128) + 48;
    (scaled / 96).clamp(i32::MIN as i128, i32::MAX as i128) as i32
}

pub fn ease_out_cubic(t: f64) -> f64 {
    if t.is_nan() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    1.0 - (1.0 - t).powi(3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub struct PlaceInput {
    pub anchor: Rect,
    pub cursor_fallback: bool,
    pub pill_body: (i32, i32),
    pub shadow_pad: i32,
    pub work: Rect,
    pub gap: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitSeg {
    pub index: usize,
    pub x0: i32,
    pub x1: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub side: Side,
}

fn sat_i32(value: i64) -> i32 {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn clamp_axis_i64(origin: i64, size: i64, work_origin: i64, work_size: i64) -> i64 {
    let size = size.max(0);
    let work_size = work_size.max(0);
    if work_size == 0 {
        return work_origin;
    }
    // If the window is larger than the work area, align it at the work
    // origin instead of producing an origin outside the work area.
    let max_origin = work_origin + (work_size - size).max(0);
    origin.clamp(work_origin, max_origin)
}

pub fn clamp_axis(origin: i32, size: i32, work_origin: i32, work_size: i32) -> i32 {
    sat_i32(clamp_axis_i64(
        i64::from(origin),
        i64::from(size),
        i64::from(work_origin),
        i64::from(work_size),
    ))
}

pub fn place(input: &PlaceInput) -> (i32, i32) {
    let placement = place_sticky(input, None, 0);
    (placement.x, placement.y)
}

/// Place the pill window with optional above/below hysteresis.
///
/// When `previous` is `Some(side)`, that side is kept while it remains inside
/// the work area (possibly after clamping against the work area edge) and
/// keeps at least `min_clearance` pixels between the pill body and the anchor.
/// Otherwise the fresh placement rule applies (prefer above, else below, then
/// clamp). `place` is exactly `place_sticky(input, None, 0)`.
pub fn place_sticky(
    input: &PlaceInput,
    previous: Option<Side>,
    min_clearance: i32,
) -> Placement {
    let anchor = input.anchor;
    let anchor_w = i64::from(anchor.w.max(0));
    let anchor_h = i64::from(anchor.h.max(0));
    let body_w = i64::from(input.pill_body.0.max(0));
    let body_h = i64::from(input.pill_body.1.max(0));
    let pad = i64::from(input.shadow_pad.max(0));
    let gap = i64::from(input.gap.max(0));
    let win_w = body_w + pad * 2;
    let win_h = body_h + pad * 2;

    let work = input.work;
    if work.w <= 0 || work.h <= 0 {
        return Placement {
            x: work.x,
            y: work.y,
            side: previous.unwrap_or(Side::Above),
        };
    }
    let work_y = i64::from(work.y);
    let work_h = i64::from(work.h);

    let anchor_x = i64::from(anchor.x);
    let anchor_y = i64::from(anchor.y);
    let center_x = if input.cursor_fallback {
        anchor_x
    } else {
        anchor_x + anchor_w / 2
    };
    let window_x = center_x - body_w / 2 - pad;
    let x = clamp_axis(sat_i32(window_x), sat_i32(win_w), work.x, work.w);

    let above_y = anchor_y - gap - body_h - pad;
    let below_body_y = if input.cursor_fallback {
        anchor_y + gap
    } else {
        anchor_y + anchor_h + gap
    };
    let below_y = below_body_y - pad;

    let fits_y = |y: i64| y >= work_y && y + win_h <= work_y + work_h;
    let max_y = work_y + (work_h - win_h).max(0);
    let clamp_y = |y: i64| if win_h > work_h { work_y } else { y.clamp(work_y, max_y) };
    let min_clearance = i64::from(min_clearance.max(0));
    let clearance = |side: Side, y: i64| -> i64 {
        match side {
            Side::Above => anchor_y - (y + pad + body_h),
            Side::Below => (y + pad) - (anchor_y + anchor_h),
        }
    };
    let side_kept = |side: Side| -> Option<i64> {
        if win_h > work_h {
            return None;
        }
        let raw = match side {
            Side::Above => above_y,
            Side::Below => below_y,
        };
        if fits_y(raw) {
            return Some(raw);
        }
        let clamped = clamp_y(raw);
        (fits_y(clamped) && clearance(side, clamped) >= min_clearance).then_some(clamped)
    };

    if let Some(side) = previous {
        if let Some(y) = side_kept(side) {
            return Placement { x, y: sat_i32(y), side };
        }
    }

    let side = if fits_y(above_y) { Side::Above } else { Side::Below };
    let raw = match side {
        Side::Above => above_y,
        Side::Below => below_y,
    };
    let y = if fits_y(raw) {
        raw
    } else {
        clamp_axis_i64(raw, win_h, work_y, work_h)
    };
    Placement { x, y: sat_i32(y), side }
}

pub fn hit_segment(x: i32, y: i32, pill: Rect, segs: &[HitSeg]) -> Option<usize> {
    if !point_in_pill(x, y, pill) {
        return None;
    }
    for seg in segs {
        if x >= seg.x0 && x < seg.x1 {
            return Some(seg.index);
        }
    }
    segs.iter()
        .find(|seg| x >= seg.x0 && x == seg.x1)
        .map(|seg| seg.index)
}

/// The centre of the actual raster pixel, as sampled by Direct2D's rounded
/// rectangle. Unlike the legacy click hit helper, this is symmetric at the
/// left/right ends and never includes shadow or a pixel past the body.
pub fn painted_segment(x: i32, y: i32, pill: Rect, segs: &[HitSeg]) -> Option<usize> {
    if pill.w <= 0 || pill.h <= 0 {
        return None;
    }
    let w = f64::from(pill.w);
    let h = f64::from(pill.h);
    let px = f64::from(x) + 0.5 - f64::from(pill.x);
    let py = f64::from(y) + 0.5 - f64::from(pill.y);
    if !px.is_finite() || !py.is_finite() || px < 0.0 || px >= w || py < 0.0 || py >= h {
        return None;
    }
    let ry = h * 0.5;
    let rx = ry.min(w * 0.5);
    if !(rx > 0.0) {
        return None;
    }
    let dx = (px - px.clamp(rx, w - rx)) / rx;
    let dy = (py - ry) / ry;
    let outside = dx * dx + dy * dy > 1.0;
    if !dx.is_finite() || !dy.is_finite() || outside {
        return None;
    }
    segs.iter().find(|seg| x >= seg.x0 && x < seg.x1).map(|seg| seg.index)
}

fn point_in_pill(x: i32, y: i32, pill: Rect) -> bool {
    if pill.w <= 0 || pill.h <= 0 {
        return false;
    }
    let radius = pill.h / 2;
    if radius <= 0 {
        return false;
    }
    let x128 = i128::from(x);
    let y128 = i128::from(y);
    let radius128 = i128::from(radius);
    let cy = i128::from(pill.y) + radius128;
    let left_cx = i128::from(pill.x) + radius128;
    let right_cx = i128::from(pill.x) + i128::from(pill.w) - radius128;
    let r2 = radius128 * radius128;
    let in_circle = |cx: i128| {
        let dx = x128 - cx;
        let dy = y128 - cy;
        dx * dx + dy * dy <= r2
    };
    if right_cx < left_cx {
        return in_circle(i128::from(pill.x) + i128::from(pill.w) / 2);
    }
    if x128 < left_cx {
        in_circle(left_cx)
    } else if x128 > right_cx {
        in_circle(right_cx)
    } else {
        y128 >= i128::from(pill.y) && y128 <= i128::from(pill.y) + i128::from(pill.h)
    }
}

fn coord_plausible(value: i32) -> bool {
    (MIN_PLAUSIBLE_COORD..=MAX_PLAUSIBLE_COORD).contains(&value)
}

/// Basic rectangle sanity: non-negative size, plausible coordinates and no
/// coordinate/size overflow or absurd extent.
pub fn rect_is_plausible(rect: Rect) -> bool {
    if rect.w < 0 || rect.h < 0 {
        return false;
    }
    if !coord_plausible(rect.x) || !coord_plausible(rect.y) {
        return false;
    }
    let right = i64::from(rect.x) + i64::from(rect.w);
    let bottom = i64::from(rect.y) + i64::from(rect.h);
    right <= i64::from(MAX_PLAUSIBLE_COORD) && bottom <= i64::from(MAX_PLAUSIBLE_COORD)
}

/// Shape limits for a caret/anchor rectangle from a native caret, Scintilla,
/// or a UIA caret range. A zero-width insertion caret is allowed; zero height
/// is not.
pub fn is_plausible_caret(rect: Rect) -> bool {
    rect_is_plausible(rect)
        && rect.w >= 0
        && rect.w <= CARET_MAX_WIDTH
        && rect.h > 0
        && rect.h <= CARET_MAX_HEIGHT
}

/// Shape limits for a single-line UIA element fallback rectangle.
pub fn is_plausible_element(rect: Rect) -> bool {
    rect_is_plausible(rect) && rect.w > 0 && rect.h > 0 && rect.h <= ELEMENT_MAX_HEIGHT
}

pub fn point_in_rect(x: i32, y: i32, rect: Rect) -> bool {
    if rect.w <= 0 || rect.h <= 0 {
        return false;
    }
    let x64 = i64::from(x);
    let y64 = i64::from(y);
    x64 >= i64::from(rect.x)
        && x64 < i64::from(rect.x) + i64::from(rect.w)
        && y64 >= i64::from(rect.y)
        && y64 < i64::from(rect.y) + i64::from(rect.h)
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    if a.w <= 0 || a.h <= 0 || b.w <= 0 || b.h <= 0 {
        return false;
    }
    let ax1 = i64::from(a.x) + i64::from(a.w);
    let ay1 = i64::from(a.y) + i64::from(a.h);
    let bx1 = i64::from(b.x) + i64::from(b.w);
    let by1 = i64::from(b.y) + i64::from(b.h);
    i64::from(a.x) < bx1
        && ax1 > i64::from(b.x)
        && i64::from(a.y) < by1
        && ay1 > i64::from(b.y)
}

/// Returns true when `anchor` touches or overlaps `outer` (expanded by
/// `tolerance`). Zero-width insertion carets are treated as a one-pixel
/// sliver so a caret exactly on a boundary still counts.
fn anchor_touches_rect(anchor: Rect, outer: Rect, tolerance: i32) -> bool {
    if outer.w <= 0 || outer.h <= 0 {
        return false;
    }
    let tol = i64::from(tolerance.max(0));
    let ax0 = i64::from(anchor.x);
    let ay0 = i64::from(anchor.y);
    let ax1 = ax0 + i64::from(anchor.w.max(1));
    let ay1 = ay0 + i64::from(anchor.h.max(1));
    let ox0 = i64::from(outer.x) - tol;
    let oy0 = i64::from(outer.y) - tol;
    let ox1 = i64::from(outer.x) + i64::from(outer.w) + tol;
    let oy1 = i64::from(outer.y) + i64::from(outer.h) + tol;
    ax0 < ox1 && ax1 > ox0 && ay0 < oy1 && ay1 > oy0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorSource {
    NativeCaret,
    Scintilla,
    UiaCaret,
    UiaElement,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorEvidence {
    pub rect: Rect,
    pub source: AnchorSource,
    pub job_started_ms: u64,
    pub last_caret_move_ms: u64,
    pub now_ms: u64,
    pub element_identity_checked: bool,
    pub non_password: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorBounds {
    /// Client screen rectangle of the focused native input control.
    pub host: Rect,
    /// Screen rectangle of the monitor that should own the anchor.
    pub monitor: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaretCandidate {
    pub positive: bool,
    pub rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorPolicy {
    pub allow_cursor: bool,
    pub cursor_recent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorChoice {
    Show {
        rect: Rect,
        source: AnchorSource,
        cursor: bool,
    },
    Hide,
}

fn bounds_usable(bounds: &AnchorBounds) -> bool {
    let valid = |rect: Rect| rect.w > 0 && rect.h > 0 && rect_is_plausible(rect);
    valid(bounds.host) && valid(bounds.monitor)
}

/// A worker result is fresh only if the query started after the most recent
/// observed caret move and the clock ordering is sane.
pub fn result_is_fresh(job_started_ms: u64, last_caret_move_ms: u64, now_ms: u64) -> bool {
    if job_started_ms == 0 || now_ms < job_started_ms {
        return false;
    }
    if job_started_ms < last_caret_move_ms {
        return false;
    }
    if now_ms.saturating_sub(job_started_ms) > STALE_JOB_MS
        && last_caret_move_ms > job_started_ms
    {
        return false;
    }
    true
}

/// Validate an anchor rectangle and evidence, returning a confidence score or
/// `None` when it must not be used.
pub fn validate_anchor(ev: &AnchorEvidence, bounds: &AnchorBounds) -> Option<u8> {
    if !bounds_usable(bounds) {
        return None;
    }
    let inside = |rect: Rect| {
        anchor_touches_rect(rect, bounds.host, HOST_TOLERANCE_PX)
            && anchor_touches_rect(rect, bounds.monitor, 0)
    };
    match ev.source {
        AnchorSource::NativeCaret => {
            if !is_plausible_caret(ev.rect) || !inside(ev.rect) {
                return None;
            }
            Some(CONFIDENCE_NATIVE_CARET)
        }
        AnchorSource::Scintilla => {
            if !is_plausible_caret(ev.rect)
                || !result_is_fresh(ev.job_started_ms, ev.last_caret_move_ms, ev.now_ms)
                || !inside(ev.rect)
            {
                return None;
            }
            Some(CONFIDENCE_SCINTILLA)
        }
        AnchorSource::UiaCaret => {
            if !ev.element_identity_checked
                || !is_plausible_caret(ev.rect)
                || !result_is_fresh(ev.job_started_ms, ev.last_caret_move_ms, ev.now_ms)
                || !inside(ev.rect)
            {
                return None;
            }
            Some(CONFIDENCE_UIA_CARET)
        }
        AnchorSource::UiaElement => {
            if !ev.element_identity_checked
                || !is_plausible_element(ev.rect)
                || !result_is_fresh(ev.job_started_ms, ev.last_caret_move_ms, ev.now_ms)
                || ev.rect.w > bounds.host.w
                || !inside(ev.rect)
            {
                return None;
            }
            Some(CONFIDENCE_UIA_ELEMENT)
        }
        AnchorSource::Cursor => {
            if ev.rect.w != 0 || ev.rect.h != 0 || !rect_is_plausible(ev.rect) {
                return None;
            }
            (point_in_rect(ev.rect.x, ev.rect.y, bounds.host)
                && point_in_rect(ev.rect.x, ev.rect.y, bounds.monitor))
                .then_some(CONFIDENCE_CURSOR)
        }
    }
}

fn geometry_allowed(rect: Rect, source: AnchorSource, bounds: &AnchorBounds) -> bool {
    let ev = AnchorEvidence {
        rect,
        source,
        job_started_ms: 1,
        last_caret_move_ms: 0,
        now_ms: 1,
        element_identity_checked: true,
        non_password: None,
    };
    validate_anchor(&ev, bounds).is_some()
}

/// Select the anchor to paint from already-collected evidence.
///
/// Order: UIA rectangle, native caret, then (only when the policy explicitly
/// allows a recent pointer inside the host) the cursor. A blinking native
/// caret without usable geometry never falls back to the cursor.
pub fn select_anchor(
    native: CaretCandidate,
    uia: Option<Rect>,
    cursor: Option<Rect>,
    policy: &AnchorPolicy,
    bounds: &AnchorBounds,
) -> AnchorChoice {
    if let Some(rect) = uia {
        for source in [AnchorSource::UiaCaret, AnchorSource::UiaElement] {
            if geometry_allowed(rect, source, bounds) {
                return AnchorChoice::Show { rect, source, cursor: false };
            }
        }
    }
    if native.positive {
        if let Some(rect) = native.rect {
            if geometry_allowed(rect, AnchorSource::NativeCaret, bounds) {
                return AnchorChoice::Show {
                    rect,
                    source: AnchorSource::NativeCaret,
                    cursor: false,
                };
            }
        }
        return AnchorChoice::Hide;
    }
    if policy.allow_cursor && policy.cursor_recent {
        if let Some(rect) = cursor {
            if geometry_allowed(rect, AnchorSource::Cursor, bounds) {
                return AnchorChoice::Show {
                    rect,
                    source: AnchorSource::Cursor,
                    cursor: true,
                };
            }
        }
    }
    AnchorChoice::Hide
}

fn rect_delta(a: Rect, b: Rect) -> i32 {
    let delta = |x: i32, y: i32| (i64::from(x) - i64::from(y)).abs();
    let max = delta(a.x, b.x)
        .max(delta(a.y, b.y))
        .max(delta(a.w, b.w))
        .max(delta(a.h, b.h));
    max.min(i64::from(i32::MAX)) as i32
}

/// Maximum per-edge difference between two anchor rectangles.
pub fn anchor_delta(a: Rect, b: Rect) -> i32 {
    rect_delta(a, b)
}

/// True when consecutive anchors differ by at most `threshold_px` on every
/// edge, i.e. only sub-threshold jitter happened.
pub fn anchors_within(a: Rect, b: Rect, threshold_px: i32) -> bool {
    rect_delta(a, b) <= threshold_px.max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        x: 4,
        y: 4,
        w: 1912,
        h: 1072,
    };

    fn placed(anchor: Rect, gap: i32, cursor: bool) -> (i32, i32) {
        place(&PlaceInput {
            anchor,
            cursor_fallback: cursor,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: WORK,
            gap,
        })
    }

    fn input(anchor: Rect, gap: i32, cursor: bool) -> PlaceInput {
        PlaceInput {
            anchor,
            cursor_fallback: cursor,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: WORK,
            gap,
        }
    }

    #[test]
    fn scale_and_ease() {
        assert_eq!(px(32, 96), 32);
        assert_eq!(px(32, 144), 48);
        assert_eq!(px(1, 144), 2);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(0.5), 0.875);
    }

    #[test]
    fn scale_and_ease_are_hardened() {
        for (dpi, expected) in [
            (96, 8),
            (120, 10),
            (144, 12),
            (168, 14),
            (192, 16),
            (216, 18),
            (240, 20),
        ] {
            assert_eq!(px(8, dpi), expected, "dpi {dpi}");
        }
        assert_eq!(px(i32::MAX, u32::MAX), i32::MAX);
        assert_eq!(px(i32::MAX, 96), i32::MAX);
        assert_eq!(px(0, 144), 0);
        assert_eq!(px(-8, 144), -8);
        assert_eq!(px(1, 0), 0);
        assert_eq!(ease_out_cubic(f64::NAN), 0.0);
        assert_eq!(ease_out_cubic(f64::NEG_INFINITY), 0.0);
        assert_eq!(ease_out_cubic(f64::INFINITY), 1.0);
        assert_eq!(ease_out_cubic(-0.5), 0.0);
        assert_eq!(ease_out_cubic(1.5), 1.0);
    }

    #[test]
    fn place_matches_the_numeric_table() {
        assert_eq!(
            placed(Rect { x: 500, y: 400, w: 2, h: 18 }, 8, false),
            (429, 348)
        );
        assert_eq!(
            placed(Rect { x: 500, y: 10, w: 2, h: 18 }, 8, false),
            (429, 24)
        );
        assert_eq!(
            placed(Rect { x: 100, y: 30, w: 0, h: 0 }, 12, true),
            (28, 30)
        );
        assert_eq!(
            placed(Rect { x: 1899, y: 400, w: 2, h: 18 }, 8, false),
            (1772, 348)
        );
    }

    #[test]
    fn place_handles_extremes_without_overflow() {
        assert_eq!(
            placed(Rect { x: i32::MIN, y: 400, w: 0, h: 0 }, 12, true),
            (4, 344)
        );
        assert_eq!(
            placed(Rect { x: 500, y: i32::MAX, w: 2, h: 18 }, 8, false),
            (429, 1020)
        );
        assert_eq!(
            placed(Rect { x: i32::MAX, y: 400, w: 2, h: 18 }, 8, false),
            (1772, 348)
        );
        assert_eq!(
            placed(Rect { x: i32::MIN, y: i32::MIN, w: i32::MAX, h: i32::MAX }, 8, false),
            (4, 4)
        );
        // Negative monitor regression: left/top monitor work area.
        let negative = PlaceInput {
            anchor: Rect { x: -1900, y: 400, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: -1916, y: 4, w: 1912, h: 1072 },
            gap: 8,
        };
        assert_eq!(place(&negative), (-1916, 348));
        let negative_full = PlaceInput {
            anchor: Rect { x: -1000, y: 500, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: -2560, y: 0, w: 2560, h: 1440 },
            gap: 8,
        };
        assert_eq!(place(&negative_full), (-1071, 448));
    }

    #[test]
    fn place_handles_small_empty_and_negative_work_areas() {
        let oversized = PlaceInput {
            anchor: Rect { x: 0, y: 0, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: -500, y: -300, w: 80, h: 40 },
            gap: 8,
        };
        assert_eq!(place(&oversized), (-500, -300));
        let empty = PlaceInput {
            anchor: Rect { x: 500, y: 400, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: 4, y: 4, w: 0, h: 0 },
            gap: 8,
        };
        assert_eq!(place(&empty), (4, 4));
        let negative_work = PlaceInput {
            anchor: Rect { x: 500, y: 400, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: 4, y: 4, w: -10, h: -20 },
            gap: 8,
        };
        assert_eq!(place(&negative_work), (4, 4));
        let tiny = PlaceInput {
            anchor: Rect { x: 500, y: 400, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: 10, y: 20, w: 144, h: 56 },
            gap: 8,
        };
        assert_eq!(place(&tiny), (10, 20));
    }

    #[test]
    fn place_sanitizes_negative_metrics_and_anchor_size() {
        assert_eq!(
            placed(Rect { x: 500, y: 400, w: -10, h: -4 }, 8, false),
            (428, 348)
        );
        let negative_metrics = PlaceInput {
            anchor: Rect { x: 500, y: 400, w: -10, h: -4 },
            cursor_fallback: false,
            pill_body: (-120, -32),
            shadow_pad: -12,
            work: WORK,
            gap: -8,
        };
        let (x, y) = place(&negative_metrics);
        assert!(x >= WORK.x && x <= WORK.x + WORK.w);
        assert!(y >= WORK.y && y <= WORK.y + WORK.h);
        assert_eq!((x, y), (500, 400));
    }

    #[test]
    fn clamp_axis_is_consistent_for_oversized_and_empty_work() {
        assert_eq!(clamp_axis(-50, 144, 4, 1912), 4);
        assert_eq!(clamp_axis(500, 144, 4, 1912), 500);
        assert_eq!(clamp_axis(5000, 144, 4, 1912), 1772);
        assert_eq!(clamp_axis(5000, 144, -500, 80), -500);
        assert_eq!(clamp_axis(-900, 144, -500, 80), -500);
        assert_eq!(clamp_axis(500, 144, 4, 0), 4);
        assert_eq!(clamp_axis(500, 144, 4, -10), 4);
        assert_eq!(clamp_axis(50, -10, -20, 100), 50);
        assert_eq!(clamp_axis(-100, -10, -20, 100), -20);
        assert_eq!(clamp_axis(1000, -10, -20, 100), 80);
    }

    #[test]
    fn sticky_side_keeps_above_across_the_flip_boundary() {
        let anchor = Rect { x: 500, y: 55, w: 2, h: 18 };
        let fresh = place_sticky(&input(anchor, 8, false), None, 4);
        assert_eq!(fresh, Placement { x: 429, y: 69, side: Side::Below });
        let sticky = place_sticky(&input(anchor, 8, false), Some(Side::Above), 4);
        assert_eq!(sticky, Placement { x: 429, y: 4, side: Side::Above });
        // Body bottom is 4 + 12 + 32 = 48; clearance to y=55 is 7 >= 4.
    }

    #[test]
    fn sticky_side_flips_when_clamped_clearance_is_too_small() {
        let anchor = Rect { x: 500, y: 50, w: 2, h: 18 };
        let placement = place_sticky(&input(anchor, 8, false), Some(Side::Above), 4);
        assert_eq!(placement.side, Side::Below);
        assert_eq!((placement.x, placement.y), (429, 64));
        // Without hysteresis the fresh rule flips below as well.
        assert_eq!(placed(anchor, 8, false), (429, 64));
    }

    #[test]
    fn sticky_side_keeps_below_when_below_is_still_valid() {
        let anchor = Rect { x: 500, y: 60, w: 2, h: 18 };
        let fresh = place_sticky(&input(anchor, 8, false), None, 4);
        assert_eq!(fresh, Placement { x: 429, y: 8, side: Side::Above });
        let sticky = place_sticky(&input(anchor, 8, false), Some(Side::Below), 4);
        assert_eq!(sticky, Placement { x: 429, y: 74, side: Side::Below });
    }

    #[test]
    fn sticky_side_clamps_below_until_clearance_fails() {
        let anchor = Rect { x: 500, y: 1010, w: 2, h: 18 };
        let kept = place_sticky(&input(anchor, 8, false), Some(Side::Below), 4);
        assert_eq!(kept, Placement { x: 429, y: 1020, side: Side::Below });
        let flipped = place_sticky(&input(anchor, 8, false), Some(Side::Below), 8);
        assert_eq!(flipped.side, Side::Above);
        assert_eq!(flipped.y, 958);
    }

    #[test]
    fn sticky_side_handles_cursor_and_empty_work() {
        let cursor = Rect { x: 500, y: 55, w: 0, h: 0 };
        let sticky = place_sticky(&input(cursor, 12, true), Some(Side::Above), 4);
        assert_eq!(sticky.side, Side::Above);
        assert_eq!((sticky.x, sticky.y), (428, 4));
        let empty = PlaceInput {
            anchor: Rect { x: 500, y: 400, w: 2, h: 18 },
            cursor_fallback: false,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect { x: 7, y: 9, w: 0, h: 10 },
            gap: 8,
        };
        let placement = place_sticky(&empty, Some(Side::Below), 4);
        assert_eq!((placement.x, placement.y, placement.side), (7, 9, Side::Below));
    }

    fn bounds() -> AnchorBounds {
        AnchorBounds {
            host: Rect { x: 100, y: 100, w: 800, h: 600 },
            monitor: Rect { x: 0, y: 0, w: 1920, h: 1080 },
        }
    }

    fn evidence(rect: Rect, source: AnchorSource) -> AnchorEvidence {
        AnchorEvidence {
            rect,
            source,
            job_started_ms: 100,
            last_caret_move_ms: 90,
            now_ms: 150,
            element_identity_checked: true,
            non_password: Some(false),
        }
    }

    #[test]
    fn validate_anchor_accepts_negative_monitors_and_rejects_junk() {
        let b = AnchorBounds {
            host: Rect { x: -2000, y: 100, w: 800, h: 600 },
            monitor: Rect { x: -2560, y: 0, w: 2560, h: 1440 },
        };
        let mut ev = evidence(Rect { x: -1900, y: 500, w: 1, h: 18 }, AnchorSource::NativeCaret);
        assert_eq!(validate_anchor(&ev, &b), Some(CONFIDENCE_NATIVE_CARET));
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.rect = Rect { x: 500, y: 400, w: 0, h: 18 };
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_NATIVE_CARET));
        for bad in [
            Rect { x: 500, y: 400, w: 10, h: 0 },
            Rect { x: 500, y: 400, w: 1, h: 400 },
            Rect { x: 500, y: 400, w: 65, h: 18 },
            Rect { x: -32000, y: -32000, w: 1, h: 18 },
            Rect { x: 500, y: 400, w: i32::MAX, h: 18 },
            Rect { x: 500, y: 400, w: -1, h: 18 },
            Rect { x: 950, y: 400, w: 1, h: 18 }, // outside host
            Rect { x: 500, y: 400, w: 1, h: 400 }, // absurd
        ] {
            ev.rect = bad;
            assert_eq!(validate_anchor(&ev, &bounds()), None, "{bad:?}");
        }
        let invalid_bounds = AnchorBounds {
            host: Rect { x: 0, y: 0, w: 0, h: 0 },
            ..bounds()
        };
        ev.rect = Rect { x: 500, y: 400, w: 1, h: 18 };
        assert_eq!(validate_anchor(&ev, &invalid_bounds), None);
    }

    #[test]
    fn validate_anchor_checks_worker_freshness_and_identity() {
        let rect = Rect { x: 500, y: 400, w: 1, h: 18 };
        let mut ev = evidence(rect, AnchorSource::UiaCaret);
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_UIA_CARET));
        ev.element_identity_checked = false;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.element_identity_checked = true;
        ev.last_caret_move_ms = 101;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.last_caret_move_ms = 100; // same tick as job start is not stale
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_UIA_CARET));
        ev.job_started_ms = 0;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.job_started_ms = 200;
        ev.now_ms = 150;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        assert!(!result_is_fresh(0, 0, 100));
        assert!(result_is_fresh(100, 0, 100));
        assert!(result_is_fresh(100, 90, 150));
        assert!(!result_is_fresh(100, 101, 150));
        assert!(!result_is_fresh(200, 0, 100));
        assert!(result_is_fresh(100, 100, 100));
    }

    #[test]
    fn validate_anchor_handles_scintilla_uia_element_and_cursor() {
        let mut ev = evidence(Rect { x: 500, y: 400, w: 1, h: 1 }, AnchorSource::Scintilla);
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_SCINTILLA));
        ev.last_caret_move_ms = 120;
        assert_eq!(validate_anchor(&ev, &bounds()), None);

        let mut ev = evidence(Rect { x: 500, y: 400, w: 300, h: 24 }, AnchorSource::UiaElement);
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_UIA_ELEMENT));
        ev.rect.h = 81;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.rect = Rect { x: 110, y: 400, w: 801, h: 24 };
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.rect = Rect { x: 500, y: 400, w: 300, h: 24 };
        ev.element_identity_checked = false;
        assert_eq!(validate_anchor(&ev, &bounds()), None);

        let mut ev = evidence(Rect { x: 500, y: 400, w: 0, h: 0 }, AnchorSource::Cursor);
        assert_eq!(validate_anchor(&ev, &bounds()), Some(CONFIDENCE_CURSOR));
        ev.rect.x = 50;
        assert_eq!(validate_anchor(&ev, &bounds()), None);
        ev.rect = Rect { x: 500, y: 400, w: 1, h: 0 };
        assert_eq!(validate_anchor(&ev, &bounds()), None);
    }

    #[test]
    fn validate_anchor_accepts_dpi_scaled_caret_on_mounted_work_area() {
        for dpi in [96, 120, 144, 168, 192, 216, 240] {
            let caret_w = px(2, dpi).max(1);
            let caret_h = px(18, dpi);
            assert!(validate_anchor(
                &evidence(
                    Rect { x: 500, y: 400, w: caret_w, h: caret_h },
                    AnchorSource::NativeCaret,
                ),
                &bounds(),
            )
            .is_some(), "dpi {dpi}");
            let work = Rect { x: 4, y: 4, w: 1912, h: 1072 };
            let (x, y) = place(&PlaceInput {
                anchor: Rect { x: 500, y: 400, w: caret_w, h: caret_h },
                cursor_fallback: false,
                pill_body: (px(120, dpi), px(32, dpi)),
                shadow_pad: px(12, dpi),
                work,
                gap: px(8, dpi),
            });
            assert!(x >= work.x && x + px(120, dpi) + px(24, dpi) <= work.x + work.w, "dpi {dpi} x");
            assert!(y >= work.y && y + px(32, dpi) + px(24, dpi) <= work.y + work.h, "dpi {dpi} y");
        }
    }

    #[test]
    fn select_anchor_never_uses_unreliable_geometry_or_disallowed_cursor() {
        let b = bounds();
        let native = CaretCandidate {
            positive: true,
            rect: Some(Rect { x: 500, y: 400, w: 1, h: 18 }),
        };
        assert_eq!(
            select_anchor(native, None, None, &AnchorPolicy::default(), &b),
            AnchorChoice::Show {
                rect: Rect { x: 500, y: 400, w: 1, h: 18 },
                source: AnchorSource::NativeCaret,
                cursor: false,
            }
        );
        let blinking_without_rect = CaretCandidate { positive: true, rect: None };
        let cursor = Some(Rect { x: 500, y: 400, w: 0, h: 0 });
        let policy_on = AnchorPolicy { allow_cursor: true, cursor_recent: true };
        assert_eq!(
            select_anchor(blinking_without_rect, None, cursor, &policy_on, &b),
            AnchorChoice::Hide
        );
        assert_eq!(
            select_anchor(CaretCandidate::default(), None, cursor, &AnchorPolicy::default(), &b),
            AnchorChoice::Hide
        );
        assert_eq!(
            select_anchor(
                CaretCandidate::default(),
                None,
                cursor,
                &AnchorPolicy { allow_cursor: true, cursor_recent: false },
                &b,
            ),
            AnchorChoice::Hide
        );
        assert_eq!(
            select_anchor(CaretCandidate::default(), None, cursor, &policy_on, &b),
            AnchorChoice::Show { rect: cursor.unwrap(), source: AnchorSource::Cursor, cursor: true }
        );
        let outside = Some(Rect { x: 50, y: 400, w: 0, h: 0 });
        assert_eq!(
            select_anchor(CaretCandidate::default(), None, outside, &policy_on, &b),
            AnchorChoice::Hide
        );
        let uia = Rect { x: 500, y: 400, w: 2, h: 18 };
        assert_eq!(
            select_anchor(CaretCandidate::default(), Some(uia), None, &AnchorPolicy::default(), &b),
            AnchorChoice::Show { rect: uia, source: AnchorSource::UiaCaret, cursor: false }
        );
        let bad_uia = Rect { x: 500, y: 400, w: 2, h: 0 };
        assert_eq!(
            select_anchor(native, Some(bad_uia), None, &AnchorPolicy::default(), &b),
            AnchorChoice::Show {
                rect: Rect { x: 500, y: 400, w: 1, h: 18 },
                source: AnchorSource::NativeCaret,
                cursor: false,
            }
        );
    }

    #[test]
    fn rect_helpers_are_overflow_safe() {
        assert!(rect_is_plausible(Rect { x: 0, y: 0, w: 1920, h: 1080 }));
        assert!(rect_is_plausible(Rect { x: -2560, y: -100, w: 100, h: 100 }));
        assert!(!rect_is_plausible(Rect { x: 0, y: 0, w: -1, h: 10 }));
        assert!(!rect_is_plausible(Rect { x: 0, y: 0, w: -1, h: -1 }));
        assert!(!rect_is_plausible(Rect { x: 32700, y: 0, w: 100, h: 1 }));
        assert!(!rect_is_plausible(Rect { x: 0, y: 0, w: i32::MAX, h: 1 }));
        assert!(!rect_is_plausible(Rect { x: i32::MIN, y: 0, w: 1, h: 1 }));
        assert!(is_plausible_caret(Rect { x: 0, y: 0, w: 0, h: 18 }));
        assert!(is_plausible_caret(Rect { x: 0, y: 0, w: 1, h: 1 }));
        assert!(!is_plausible_caret(Rect { x: 0, y: 0, w: 0, h: 0 }));
        assert!(!is_plausible_caret(Rect { x: 0, y: 0, w: 65, h: 18 }));
        assert!(is_plausible_element(Rect { x: 0, y: 0, w: 400, h: 80 }));
        assert!(!is_plausible_element(Rect { x: 0, y: 0, w: 400, h: 81 }));
        assert!(point_in_rect(10, 10, Rect { x: 10, y: 10, w: 5, h: 5 }));
        assert!(!point_in_rect(15, 10, Rect { x: 10, y: 10, w: 5, h: 5 }));
        assert!(!point_in_rect(10, 10, Rect { x: 10, y: 10, w: 0, h: 5 }));
        assert!(rects_overlap(
            Rect { x: 0, y: 0, w: 10, h: 10 },
            Rect { x: 5, y: 5, w: 10, h: 10 }
        ));
        assert!(!rects_overlap(
            Rect { x: 0, y: 0, w: 10, h: 10 },
            Rect { x: 10, y: 0, w: 10, h: 10 }
        ));
        assert!(anchor_touches_rect(
            Rect { x: 98, y: 200, w: 0, h: 18 },
            Rect { x: 100, y: 100, w: 800, h: 600 },
            HOST_TOLERANCE_PX
        ));
        assert!(!anchor_touches_rect(
            Rect { x: 97, y: 200, w: 0, h: 18 },
            Rect { x: 100, y: 100, w: 800, h: 600 },
            HOST_TOLERANCE_PX
        ));
        let a = Rect { x: 10, y: 20, w: 1, h: 18 };
        assert_eq!(anchor_delta(a, a), 0);
        assert_eq!(anchors_within(a, Rect { x: 11, y: 20, w: 1, h: 18 }, 1), true);
        assert_eq!(anchor_delta(a, Rect { x: 12, y: 20, w: 1, h: 18 }), 2);
        assert!(!anchors_within(a, Rect { x: 12, y: 20, w: 1, h: 18 }, 1));
        assert!(anchors_within(a, a, -5));
    }

    #[test]
    fn hit_segment_matches_the_numeric_table() {
        let pill = Rect {
            x: 12,
            y: 12,
            w: 92,
            h: 32,
        };
        let segs = [
            HitSeg {
                index: 0,
                x0: 15,
                x1: 58,
            },
            HitSeg {
                index: 1,
                x0: 58,
                x1: 101,
            },
        ];
        assert_eq!(hit_segment(0, 20, pill, &segs), None);
        assert_eq!(hit_segment(20, 28, pill, &segs), Some(0));
        assert_eq!(hit_segment(70, 28, pill, &segs), Some(1));
        assert_eq!(hit_segment(12, 12, pill, &segs), None);
        let radius = pill.h / 2;
        let cap_top_x = pill.x + radius;
        let cap_top_y = pill.y + radius - radius;
        assert_eq!(hit_segment(cap_top_x, cap_top_y, pill, &segs), Some(0));
    }

    #[test]
    fn hit_helpers_reject_degenerate_and_extreme_rects() {
        let segs = [HitSeg { index: 0, x0: i32::MIN, x1: i32::MAX }];
        for pill in [
            Rect { x: 0, y: 0, w: 0, h: 0 },
            Rect { x: 0, y: 0, w: -10, h: 10 },
            Rect { x: 0, y: 0, w: 10, h: -10 },
            Rect { x: 0, y: 0, w: 1, h: 1 },
            Rect { x: i32::MIN, y: i32::MIN, w: i32::MAX, h: i32::MAX },
        ] {
            let _ = hit_segment(i32::MIN, i32::MIN, pill, &segs);
            let _ = hit_segment(0, 0, pill, &segs);
            assert_eq!(painted_segment(i32::MIN, i32::MIN, pill, &segs), None);
        }
        let pill = Rect { x: 0, y: 0, w: 10, h: 10 };
        let seg = [HitSeg { index: 0, x0: 0, x1: 10 }];
        assert_eq!(painted_segment(5, 5, pill, &seg), Some(0));
        assert_eq!(painted_segment(0, 5, pill, &seg), Some(0));
        assert_eq!(painted_segment(0, 0, pill, &seg), None);
        assert_eq!(painted_segment(9, 9, pill, &seg), None);
        assert_eq!(painted_segment(i32::MAX, i32::MAX, pill, &segs), None);
    }
}
