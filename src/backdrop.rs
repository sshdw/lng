//! One color map behind the pill. Sample before showing the overlay, or at a
//! new location that doesn't intersect it. For continuous typing, slide the
//! map and sample just an exposed strip ahead of its advancing edge.
//!
//! Captured pixels are perishable: a frame is only used while it is young
//! (`FRAME_TTL_MS`). It fades its baked contribution out during the final
//! `FRAME_FADE_MS` and is dropped at the deadline, after which the presenter
//! composes live translucent material instead of keeping stale colors.
use crate::switch_layout::{active_owner, FocusOwner};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowDisplayAffinity, GetWindowRect, IsWindowVisible,
};

/// Maximum age of a captured frame. The presenter arms one one-shot wake at
/// `captured_at + FRAME_TTL_MS` to replace it with live material.
pub const FRAME_TTL_MS: u64 = 480;
/// During the final part of the lifetime the baked transmission fades to zero
/// so the hand-off to live material is seamless even when frames are already
/// being redrawn (motion, hover, animation).
pub const FRAME_FADE_MS: u64 = 96;
/// Edge fade width of the map in 96-DPI logical units.
pub const FADE_LOGICAL: f32 = 3.0;
/// Hard cell budget for the color map (1 MiB BGRA).
pub const MAX_CELLS: usize = 262_144;

#[derive(Default)]
pub struct Backdrop {
    owner: Option<FocusOwner>,
    frame: Option<Frame>,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub cell: i32,
}

/// Luminance and local activity of a captured frame, in `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStats {
    pub mean_luma: f32,
    pub busy: f32,
}

impl FrameStats {
    pub const NEUTRAL: Self = Self {
        mean_luma: 0.5,
        busy: 0.0,
    };
}

pub struct Frame {
    area: RECT,
    cols: usize,
    rows: usize,
    cell: i32,
    // BGRX, already downsampled by GDI. No raw desktop screenshot.
    colors: Vec<[u8; 4]>,
    offset: [f32; 2],
    captured_at: u64,
    px_per_unit: f32,
    // Baked transmission strength; 1 while fresh, ramps to 0 at expiry.
    retention: f32,
    stats: FrameStats,
}

fn overlaps(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.top < b.bottom && b.left < a.right && b.top < a.bottom
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Option<RECT> {
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(RECT {
        left: x,
        top: y,
        right: x.checked_add(w)?,
        bottom: y.checked_add(h)?,
    })
}

fn region(x: i32, y: i32, w: i32, h: i32) -> Option<RECT> {
    if !(8..=2048).contains(&w) || !(8..=384).contains(&h) {
        return None;
    }
    rect(x, y, w, h)
}

/// Physical-pixel grid up to `MAX_CELLS` cells. Small and medium pills get
/// 1:1 cells (no driver-dependent downsampling); very large layouts use the
/// smallest integer cell size that fits the budget.
pub fn grid(w: i32, h: i32) -> Grid {
    let w = w.max(1) as usize;
    let h = h.max(1) as usize;
    let mut cell = 1usize;
    loop {
        let cols = (w + cell - 1) / cell;
        let rows = (h + cell - 1) / cell;
        if cols.saturating_mul(rows) <= MAX_CELLS {
            return Grid {
                cols,
                rows,
                cell: cell as i32,
            };
        }
        cell += 1;
    }
}

/// Rec.709 mean luma and mean adjacent-cell luma difference.
pub fn frame_stats(colors: &[[u8; 4]], cols: usize, rows: usize) -> FrameStats {
    let n = cols.saturating_mul(rows);
    if cols == 0 || rows == 0 || colors.len() < n {
        return FrameStats::NEUTRAL;
    }
    let luma = |c: &[u8; 4]| {
        (0.2126 * c[2] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[0] as f32) / 255.0
    };
    let cells = &colors[..n];
    let mut sum = 0.0f32;
    for c in cells {
        sum += luma(c);
    }
    let mean_luma = (sum / n as f32).clamp(0., 1.);
    let mut diff = 0.0f32;
    let mut pairs = 0usize;
    for y in 0..rows {
        for x in 0..cols {
            let i = y * cols + x;
            let l = luma(&cells[i]);
            if x + 1 < cols {
                diff += (l - luma(&cells[i + 1])).abs();
                pairs += 1;
            }
            if y + 1 < rows {
                diff += (l - luma(&cells[i + cols])).abs();
                pairs += 1;
            }
        }
    }
    let busy = if pairs == 0 {
        0.0
    } else {
        (diff / pairs as f32).clamp(0., 1.)
    };
    FrameStats { mean_luma, busy }
}

/// Baked transmission strength at `age_ms`: 1 while fresh, linear fade over
/// the last `FRAME_FADE_MS`, 0 at/after the TTL.
pub fn frame_retention(age_ms: u64) -> f32 {
    if age_ms >= FRAME_TTL_MS {
        0.0
    } else if age_ms + FRAME_FADE_MS <= FRAME_TTL_MS {
        1.0
    } else {
        (FRAME_TTL_MS - age_ms) as f32 / FRAME_FADE_MS as f32
    }
}

/// A capture rectangle is legal only when it is non-empty, lies inside one
/// monitor, and does not intersect the pill window currently visible on
/// screen (otherwise we would bake our own overlay into the map).
pub(crate) fn capture_rect_legal(rect: RECT, visible_pill: Option<RECT>, monitor: RECT) -> bool {
    if rect.left >= rect.right || rect.top >= rect.bottom {
        return false;
    }
    if rect.left < monitor.left
        || rect.top < monitor.top
        || rect.right > monitor.right
        || rect.bottom > monitor.bottom
    {
        return false;
    }
    !visible_pill.is_some_and(|pill| overlaps(rect, pill))
}

impl Backdrop {
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    #[allow(dead_code)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn drop_frame(&mut self) -> bool {
        if self.frame.take().is_some() {
            self.bump();
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.drop_frame();
        self.owner = None;
    }

    /// Drop the current frame (scene/content invalidation). Returns true when
    /// a frame was actually removed, i.e. the surface must be recomposed.
    pub fn invalidate(&mut self) -> bool {
        self.drop_frame()
    }

    /// Drop the frame once it reaches its TTL. Returns true when it expired.
    pub fn expire(&mut self, now: u64) -> bool {
        let stale = self
            .frame
            .as_ref()
            .is_some_and(|f| now.saturating_sub(f.captured_at) >= FRAME_TTL_MS);
        if stale {
            self.drop_frame();
        }
        stale
    }

    /// Next TTL expiry deadline, when a frame is alive.
    pub fn next_deadline(&self) -> Option<u64> {
        self.frame
            .as_ref()
            .map(|f| f.captured_at.saturating_add(FRAME_TTL_MS))
    }

    /// True when the presenter needs to recompose its cached surface.
    ///
    /// Returns true whenever the effective backdrop changes: frame created,
    /// extended, shifted, dropped (disabled / size / owner / foreground / TTL)
    /// or its expiry fade strength changed. A stationary fresh frame returns
    /// false so the cached DIB and layered window are reused.
    pub fn prepare(
        &mut self,
        pill: HWND,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        now: u64,
        enabled: bool,
        px_per_unit: f32,
    ) -> bool {
        let px_per_unit = if px_per_unit.is_finite() && px_per_unit > 0.0 {
            px_per_unit
        } else {
            1.0
        };
        let mut changed = self.expire(now);
        if !enabled {
            let had = self.drop_frame();
            self.owner = None;
            return changed || had;
        }
        let Some((area, owner)) = region(x, y, w, h)
            .zip(active_owner())
            .filter(|(_, owner)| {
                !pill.0.is_null() && owner.window() == unsafe { GetForegroundWindow() }
            })
        else {
            let had = self.drop_frame();
            self.owner = None;
            return changed || had;
        };
        if self.owner != Some(owner) {
            changed |= self.drop_frame();
            self.owner = Some(owner);
        }
        if self.frame.is_some() {
            enum Step {
                Keep { changed: bool, refreshed: bool },
                Replace,
            }
            let step = {
                let frame = self.frame.as_mut().expect("frame present");
                let age = now.saturating_sub(frame.captured_at);
                if age >= FRAME_TTL_MS {
                    Step::Replace
                } else {
                    let retention = frame_retention(age);
                    let mut retention_changed = false;
                    if (frame.retention - retention).abs() > 1e-6 {
                        frame.retention = retention;
                        retention_changed = true;
                    }
                    let before = frame.offset[0];
                    match frame.reposition(area) {
                        Some(false) => Step::Keep {
                            changed: retention_changed,
                            refreshed: false,
                        },
                        Some(true) => {
                            // Moved inside the map: refresh the newly exposed
                            // leading strip only if it is legal to capture.
                            let mut refreshed = false;
                            let mut invalid = false;
                            if let Some(strip_area) = frame.leading_strip(before) {
                                let width = strip_area.right - strip_area.left;
                                let cell = frame.cell.max(1);
                                let cols = (width / cell) as usize;
                                let spec = Grid {
                                    cols,
                                    rows: frame.rows,
                                    cell,
                                };
                                if width == cols as i32 * cell && cols > 0 && cols < frame.cols {
                                    if let Some(strip) = sample_uncovered(
                                        pill,
                                        owner,
                                        strip_area,
                                        spec,
                                        now,
                                        px_per_unit,
                                    ) {
                                        if frame.extend(area, strip, now) {
                                            refreshed = true;
                                        } else {
                                            invalid = true;
                                        }
                                    }
                                }
                            }
                            if invalid {
                                Step::Replace
                            } else {
                                Step::Keep {
                                    changed: true,
                                    refreshed,
                                }
                            }
                        }
                        None => Step::Replace,
                    }
                }
            };
            match step {
                Step::Keep { changed: c, refreshed } => {
                    if refreshed {
                        self.bump();
                    }
                    return changed || c;
                }
                Step::Replace => {
                    changed |= self.drop_frame();
                }
            }
        }
        let spec = grid(area.right - area.left, area.bottom - area.top);
        if let Some(frame) = sample_uncovered(pill, owner, area, spec, now, px_per_unit) {
            self.frame = Some(frame);
            self.bump();
            changed = true;
        }
        changed
    }
}

fn sample_uncovered(
    pill: HWND,
    owner: FocusOwner,
    area: RECT,
    spec: Grid,
    now: u64,
    px_per_unit: f32,
) -> Option<Frame> {
    unsafe {
        let visible = if IsWindowVisible(pill).as_bool() {
            let mut current = RECT::default();
            if GetWindowRect(pill, &mut current).is_err() {
                return None;
            }
            Some(current)
        } else {
            None
        };
        // Cheap rejection before querying the monitor/DIB when the request
        // overlaps our own visible overlay (e.g. stationary fallback frames).
        if visible.is_some_and(|pill| overlaps(area, pill)) {
            return None;
        }
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool()
            || !capture_rect_legal(area, visible, info.rcMonitor)
        {
            return None;
        }
        let mut affinity = 0;
        if GetWindowDisplayAffinity(owner.window(), &mut affinity).is_ok() && affinity != 0 {
            return None;
        }
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let map = read_map(screen, area, spec, now, px_per_unit);
        let _ = ReleaseDC(None, screen);
        map.filter(|_| {
            GetForegroundWindow() == owner.window() && active_owner() == Some(owner)
        })
    }
}

impl Frame {
    pub fn retention(&self) -> f32 {
        self.retention
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// Fill the next few cells ahead of the moving edge in a single read.
    /// The strip starts at the map edge so it can never overlap the map or a
    /// visible pill that is inside it; the caller still re-checks legality
    /// before sampling.
    fn leading_strip(&self, before: f32) -> Option<RECT> {
        let [dx, dy] = self.offset;
        if dy.abs() > 0.16 || dx * (dx - before) <= 0. || self.cols < 16 {
            return None;
        }
        let w = self.area.right - self.area.left;
        let h = self.area.bottom - self.area.top;
        let cell = self.cell.max(1);
        let max_width = (w / 2 / cell) * cell;
        if max_width < cell {
            return None;
        }
        let count = (dx.abs() * self.cols as f32).ceil() as i32 + 4;
        let width = count.saturating_mul(cell).min(max_width);
        if width < cell || width > w / 2 {
            return None;
        }
        let left = if dx > 0. {
            self.area.right
        } else {
            self.area.left.checked_sub(width)?
        };
        rect(left, self.area.top, width, h)
    }

    fn extend(&mut self, viewport: RECT, strip: Frame, now: u64) -> bool {
        let n = strip.cols;
        let width = strip.area.right - strip.area.left;
        let cell = self.cell.max(1);
        if n == 0
            || n >= self.cols
            || strip.rows != self.rows
            || strip.cell != self.cell
            || width != n as i32 * cell
            || strip.colors.len() != n * strip.rows
            || self.colors.len() != self.cols * self.rows
        {
            return false;
        }
        if strip.area.top != self.area.top || strip.area.bottom != self.area.bottom {
            return false;
        }
        let moving_right = strip.area.left == self.area.right;
        let moving_left = strip.area.right == self.area.left;
        if !moving_right && !moving_left {
            return false;
        }
        let shift = if moving_right { width } else { -width };
        self.area.left += shift;
        self.area.right += shift;
        for (row, edge) in self
            .colors
            .chunks_exact_mut(self.cols)
            .zip(strip.colors.chunks_exact(n))
        {
            if moving_right {
                row.copy_within(n.., 0);
                row[self.cols - n..].copy_from_slice(edge);
            } else {
                row.copy_within(..self.cols - n, n);
                row[..n].copy_from_slice(edge);
            }
        }
        self.captured_at = now;
        self.retention = 1.0;
        self.stats = frame_stats(&self.colors, self.cols, self.rows);
        self.reposition(viewport).is_some()
    }

    fn reposition(&mut self, area: RECT) -> Option<bool> {
        let w = self.area.right - self.area.left;
        let h = self.area.bottom - self.area.top;
        if w <= 0
            || h <= 0
            || !overlaps(self.area, area)
            || w != area.right - area.left
            || h != area.bottom - area.top
        {
            return None;
        }
        let offset = [
            (area.left - self.area.left) as f32 / w as f32,
            (area.top - self.area.top) as f32 / h as f32,
        ];
        let changed = offset != self.offset;
        self.offset = offset;
        Some(changed)
    }

    /// Normalized, center-of-pixel coordinates, independent of render DPI.
    /// Fade into live alpha near uncovered edges instead of smearing the map.
    #[inline]
    pub fn sample(&self, u: f32, v: f32) -> Option<([f32; 3], f32)> {
        if !u.is_finite() || !v.is_finite() || self.cols < 2 || self.rows < 2 {
            return None;
        }
        let x = (u + self.offset[0]) * self.cols as f32 - 0.5;
        let y = (v + self.offset[1]) * self.rows as f32 - 0.5;
        let distance = x
            .min(y)
            .min((self.cols - 1) as f32 - x)
            .min((self.rows - 1) as f32 - y);
        if distance <= 0. {
            return None;
        }
        let col = x as usize;
        let row = y as usize;
        if row + 1 >= self.rows || col + 1 >= self.cols {
            return None;
        }
        let dx = x - col as f32;
        let dy = y - row as f32;
        let i = row * self.cols + col;
        let [a, b, c, d] = [
            self.colors[i],
            self.colors[i + 1],
            self.colors[i + self.cols],
            self.colors[i + self.cols + 1],
        ];
        let color = [2, 1, 0].map(|k| {
            let top = a[k] as f32 + dx * (b[k] as f32 - a[k] as f32);
            let bottom = c[k] as f32 + dx * (d[k] as f32 - c[k] as f32);
            top + dy * (bottom - top)
        });
        let fade_cells = (FADE_LOGICAL * self.px_per_unit / self.cell.max(1) as f32).max(1.0);
        Some((color, (distance / fade_cells).min(1.)))
    }
}

// All handles belong to this invocation. Only the color map survives.
unsafe fn read_map(
    src: HDC,
    area: RECT,
    spec: Grid,
    now: u64,
    px_per_unit: f32,
) -> Option<Frame> {
    let cols = spec.cols;
    let rows = spec.rows;
    let cell = spec.cell.max(1);
    if cols == 0 || rows == 0 || cols.checked_mul(rows)? > MAX_CELLS {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cols as i32,
            biHeight: -(rows as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let dib = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    let dst = CreateCompatibleDC(Some(src));
    let mut result = None;
    if !dst.is_invalid() {
        let previous = SelectObject(dst, dib.into());
        if !previous.is_invalid() {
            let width = area.right - area.left;
            let height = area.bottom - area.top;
            let copied = if cell == 1 {
                BitBlt(
                    dst,
                    0,
                    0,
                    cols as i32,
                    rows as i32,
                    Some(src),
                    area.left,
                    area.top,
                    SRCCOPY,
                )
                .is_ok()
            } else {
                SetStretchBltMode(dst, HALFTONE) != 0
                    && SetBrushOrgEx(dst, 0, 0, None).as_bool()
                    && StretchBlt(
                        dst,
                        0,
                        0,
                        cols as i32,
                        rows as i32,
                        Some(src),
                        area.left,
                        area.top,
                        width,
                        height,
                        SRCCOPY,
                    )
                    .as_bool()
            };
            if !bits.is_null() && copied && GdiFlush().as_bool() {
                let cells =
                    std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), rows * cols);
                let colors = cells.to_vec();
                let stats = frame_stats(&colors, cols, rows);
                result = Some(Frame {
                    area,
                    cols,
                    rows,
                    cell,
                    colors,
                    offset: [0., 0.],
                    captured_at: now,
                    px_per_unit,
                    retention: 1.0,
                    stats,
                });
            }
            SelectObject(dst, previous);
        }
        let _ = DeleteDC(dst);
    }
    let _ = DeleteObject(dib.into());
    result
}

#[cfg(test)]
pub(crate) fn synthetic_rgb(u: f32, v: f32, dark: bool) -> [u8; 3] {
    let bg = if dark {
        [23., 25., 31.]
    } else {
        [236., 241., 248.]
    };
    let a = if dark {
        [42., 165., 255.]
    } else {
        [26., 96., 200.]
    };
    let b = if dark {
        [249., 104., 140.]
    } else {
        [225., 75., 78.]
    };
    let wave = 0.50 + 0.28 * (16. * u + 0.7).sin();
    let amount = ((0.113 - (wave - v).abs()) * 120.).clamp(0., 1.);
    [0, 1, 2].map(|k| (bg[k] + amount * (a[k] + (b[k] - a[k]) * u - bg[k])) as u8)
}

#[cfg(test)]
pub(crate) fn synthetic_frame_at(
    w: i32,
    h: i32,
    dark: bool,
    captured_at: u64,
    px_per_unit: f32,
) -> Frame {
    let area = region(0, 0, w, h).unwrap();
    let spec = grid(w, h);
    let mut colors = vec![[0u8; 4]; spec.cols * spec.rows];
    for row in 0..spec.rows {
        for col in 0..spec.cols {
            let u = (col as f32 + 0.5) / spec.cols as f32;
            let v = (row as f32 + 0.5) / spec.rows as f32;
            let [r, g, b] = synthetic_rgb(u, v, dark);
            colors[row * spec.cols + col] = [b, g, r, 0];
        }
    }
    let stats = frame_stats(&colors, spec.cols, spec.rows);
    Frame {
        area,
        cols: spec.cols,
        rows: spec.rows,
        cell: spec.cell,
        colors,
        offset: [0., 0.],
        captured_at,
        px_per_unit,
        retention: 1.0,
        stats,
    }
}

#[cfg(test)]
pub(crate) fn synthetic_frame(w: i32, h: i32, dark: bool) -> Frame {
    synthetic_frame_at(w, h, dark, 0, 1.0)
}

#[cfg(test)]
impl Frame {
    pub(crate) fn set_retention(&mut self, retention: f32) {
        self.retention = retention.clamp(0., 1.);
    }
}

#[cfg(test)]
fn memory_map(w: i32, h: i32, pixel: impl Fn(i32, i32) -> [u8; 4]) -> Frame {
    let area = region(0, 0, w, h).unwrap();
    unsafe {
        let src = CreateCompatibleDC(None);
        assert!(!src.is_invalid());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let prev = SelectObject(src, dib.into());
        let pix = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (w * h) as usize);
        for (i, c) in pix.iter_mut().enumerate() {
            *c = pixel(i as i32 % w, i as i32 / w);
        }
        let frame = read_map(src, area, grid(w, h), 0, 1.0);
        SelectObject(src, prev);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(src);
        frame.unwrap()
    }
}

#[cfg(test)]
impl Backdrop {
    pub(crate) fn synthetic(&mut self, w: i32, h: i32, dark: bool) {
        self.frame = Some(synthetic_frame(w, h, dark));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_frame(cols: usize, rows: usize, cell: i32, px_per_unit: f32) -> Frame {
        let area = rect(0, 0, cols as i32 * cell, rows as i32 * cell).unwrap();
        Frame {
            area,
            cols,
            rows,
            cell,
            colors: vec![[10, 20, 30, 0]; cols * rows],
            offset: [0., 0.],
            captured_at: 0,
            px_per_unit,
            retention: 1.0,
            stats: FrameStats::NEUTRAL,
        }
    }

    #[test]
    fn grid_uses_physical_cells_within_budget() {
        for (w, h) in [
            (161, 64),
            (322, 128),
            (403, 160),
            (2048, 384),
            (5000, 500),
            (8, 8),
        ] {
            let g = grid(w, h);
            assert!(g.cols > 0 && g.rows > 0 && g.cell >= 1);
            assert!(g.cols * g.rows <= MAX_CELLS);
            assert_eq!(g.cols, (w as usize + g.cell as usize - 1) / g.cell as usize);
            assert_eq!(g.rows, (h as usize + g.cell as usize - 1) / g.cell as usize);
            if (w as usize) * (h as usize) <= MAX_CELLS {
                assert_eq!(g.cell, 1);
                assert_eq!((g.cols, g.rows), (w as usize, h as usize));
            }
        }
        for dpi in [96, 120, 144, 168, 192, 240] {
            let w = (403 * dpi) / 240;
            let h = (160 * dpi) / 240;
            let g = grid(w, h);
            assert_eq!(g.cell, 1, "dpi {dpi} must sample 1:1");
            assert_eq!((g.cols, g.rows), (w as usize, h as usize));
        }
        assert_eq!(grid(2048, 384).cell, 2);
    }

    #[test]
    fn frame_retention_fades_over_the_last_window_before_ttl() {
        assert_eq!(frame_retention(0), 1.0);
        assert_eq!(frame_retention(FRAME_TTL_MS - FRAME_FADE_MS), 1.0);
        assert_eq!(frame_retention(FRAME_TTL_MS), 0.0);
        assert_eq!(frame_retention(FRAME_TTL_MS + 1000), 0.0);
        let mut prev = 1.0;
        for age in (FRAME_TTL_MS - FRAME_FADE_MS)..=FRAME_TTL_MS {
            let r = frame_retention(age);
            assert!((0.0..=1.0).contains(&r));
            assert!(r <= prev + 1e-6, "retention must be non-increasing");
            prev = r;
        }
        let mid = frame_retention(FRAME_TTL_MS - FRAME_FADE_MS / 2);
        assert!((mid - 0.5).abs() < 0.05);
    }

    #[test]
    fn sample_coverage_fades_by_logical_distance_not_cells() {
        for (cell, px_per_unit) in [(1, 1.0f32), (1, 2.5), (2, 2.5)] {
            let cols = 200usize;
            let rows = 60usize;
            let frame = plain_frame(cols, rows, cell, px_per_unit);
            let fade_cells = (FADE_LOGICAL * px_per_unit / cell as f32).max(1.0);
            let at = |distance_cells: f32| {
                let u = (distance_cells + 0.5) / cols as f32;
                let (_, coverage) = frame.sample(u, 0.5).unwrap();
                coverage
            };
            let half = at(fade_cells * 0.5);
            assert!((half - 0.5).abs() < 0.05, "cell {cell}: half fade {half}");
            let full = at(fade_cells + 0.25);
            assert_eq!(full, 1.0);
            let none = frame.sample(0.0, 0.5);
            assert!(none.is_none());
        }
    }

    #[test]
    fn sample_never_panics_and_stays_bounded() {
        for offset in [-4., -1., -0.5, 0., 0.5, 1., 4.] {
            let mut f = plain_frame(20, 12, 1, 1.0);
            f.offset = [offset, offset * 0.5];
            for i in 0..=20 {
                for j in 0..=20 {
                    let u = i as f32 / 20. * 1.5 - 0.25;
                    let v = j as f32 / 20. * 1.5 - 0.25;
                    if let Some((color, coverage)) = f.sample(u, v) {
                        assert!((0.0..=1.0).contains(&coverage));
                        assert!(color.iter().all(|c| c.is_finite() && *c >= 0.0 && *c <= 255.0));
                    }
                }
            }
        }
    }

    #[test]
    fn frame_stats_measure_luma_and_activity() {
        let white = vec![[255, 255, 255, 0]; 16];
        let s = frame_stats(&white, 4, 4);
        assert!((s.mean_luma - 1.0).abs() < 1e-5);
        assert_eq!(s.busy, 0.0);
        let black = vec![[0, 0, 0, 0]; 16];
        let s = frame_stats(&black, 4, 4);
        assert!(s.mean_luma.abs() < 1e-5);
        assert_eq!(s.busy, 0.0);
        let mut checker = vec![[0u8; 4]; 16];
        for y in 0..4 {
            for x in 0..4 {
                if (x + y) % 2 == 0 {
                    checker[y * 4 + x] = [255, 255, 255, 0];
                }
            }
        }
        let s = frame_stats(&checker, 4, 4);
        assert!((s.mean_luma - 0.5).abs() < 1e-5);
        assert!(s.busy >= 0.1 && s.busy <= 1.0);
        for (mean, busy) in [(s.mean_luma, s.busy)] {
            assert!((0.0..=1.0).contains(&mean));
            assert!((0.0..=1.0).contains(&busy));
        }
        assert_eq!(frame_stats(&[], 0, 0), FrameStats::NEUTRAL);
    }

    #[test]
    fn expiry_invalidation_and_deadline_policy() {
        let mut backdrop = Backdrop::default();
        let mut frame = synthetic_frame_at(160, 64, true, 1000, 1.0);
        frame.retention = 1.0;
        backdrop.frame = Some(frame);
        assert_eq!(backdrop.next_deadline(), Some(1000 + FRAME_TTL_MS));
        assert!(!backdrop.expire(1000 + FRAME_TTL_MS - 1));
        assert!(backdrop.frame().is_some());
        let generation = backdrop.generation();
        assert!(backdrop.invalidate());
        assert!(backdrop.frame().is_none());
        assert!(backdrop.next_deadline().is_none());
        assert_ne!(backdrop.generation(), generation);
        assert!(!backdrop.invalidate());
        assert!(!backdrop.expire(1000 + FRAME_TTL_MS));

        let mut expired = Backdrop::default();
        expired.frame = Some(synthetic_frame_at(160, 64, false, 1000, 1.0));
        assert!(expired.expire(1000 + FRAME_TTL_MS));
        assert!(expired.frame().is_none());
        assert!(expired.next_deadline().is_none());

        let mut disabled = Backdrop::default();
        disabled.frame = Some(synthetic_frame_at(160, 64, false, 1000, 1.0));
        assert!(disabled.prepare(HWND::default(), 0, 0, 160, 64, 1000, false, 1.0));
        assert!(disabled.frame().is_none());
        assert!(!disabled.prepare(HWND::default(), 0, 0, 160, 64, 1000, false, 1.0));
    }

    #[test]
    fn capture_rect_must_be_on_monitor_and_clear_of_visible_pill() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let pill = RECT {
            left: 100,
            top: 100,
            right: 260,
            bottom: 164,
        };
        let clean = RECT {
            left: 300,
            top: 100,
            right: 460,
            bottom: 164,
        };
        assert!(capture_rect_legal(clean, None, monitor));
        assert!(capture_rect_legal(clean, Some(pill), monitor));
        let strip_ahead = RECT {
            left: 260,
            top: 100,
            right: 300,
            bottom: 164,
        };
        assert!(capture_rect_legal(strip_ahead, Some(pill), monitor));
        let own_pixels = RECT {
            left: 150,
            top: 120,
            right: 310,
            bottom: 184,
        };
        assert!(!capture_rect_legal(own_pixels, Some(pill), monitor));
        let off_monitor = RECT {
            left: 1900,
            top: 0,
            right: 2000,
            bottom: 64,
        };
        assert!(!capture_rect_legal(off_monitor, Some(pill), monitor));
        let empty = RECT {
            left: 10,
            top: 10,
            right: 10,
            bottom: 20,
        };
        assert!(!capture_rect_legal(empty, None, monitor));
    }

    #[test]
    fn map_stays_fixed_in_screen_space_and_expires_on_hide() {
        let mut source = Backdrop::default();
        source.synthetic(160, 64, true);
        let frame = source.frame.as_mut().unwrap();
        let before = frame.sample(0.5, 0.5).unwrap();
        assert_eq!(
            frame.reposition(region(20, 8, 160, 64).unwrap()),
            Some(true)
        );
        assert_eq!(frame.sample(0.375, 0.375), Some(before));
        assert_eq!(frame.sample(0.9, 0.5), None);
        assert_eq!(
            frame.reposition(region(20, 8, 160, 64).unwrap()),
            Some(false)
        );
        assert_eq!(frame.reposition(region(160, 0, 160, 64).unwrap()), None);
        assert_eq!(frame.reposition(region(0, 0, 160, 65).unwrap()), None);
        assert!(source.prepare(HWND::default(), 0, 0, 160, 64, 0, false, 1.0));
        assert!(source.frame().is_none());
    }

    #[test]
    fn sample_is_bounded_and_touching_windows_are_disjoint() {
        assert!(region(i32::MAX, 0, 150, 64).is_none());
        assert!(region(0, 0, 9999, 64).is_none());
        let a = region(-160, -100, 160, 64).unwrap();
        assert!(overlaps(a, region(-1, -100, 160, 64).unwrap()));
        assert!(!overlaps(a, region(0, -100, 160, 64).unwrap()));
        assert!(!overlaps(a, region(-160, -36, 160, 64).unwrap()));
        assert!(grid(2048, 384).cols * grid(2048, 384).rows <= MAX_CELLS);
    }

    #[test]
    fn leading_strip_plans_a_bounded_disjoint_band() {
        let mut frame = plain_frame(160, 64, 1, 1.0);
        frame.reposition(region(1, 0, 160, 64).unwrap()).unwrap();
        let strip = frame.leading_strip(0.0).unwrap();
        assert_eq!(strip.left, frame.area.right);
        assert_eq!(strip.right - strip.left, 5);
        assert!(!overlaps(strip, frame.area));
        assert!((strip.right - strip.left) <= 80);
        // A vertical drift or a reversal does not sample a strip.
        let mut drifting = plain_frame(160, 64, 1, 1.0);
        drifting.reposition(region(1, 20, 160, 64).unwrap()).unwrap();
        assert!(drifting.leading_strip(0.0).is_none());
        let mut reversing = plain_frame(160, 64, 1, 1.0);
        reversing.reposition(region(4, 0, 160, 64).unwrap()).unwrap();
        assert!(reversing.leading_strip(0.05).is_none());
        // Moving right from a negative offset (still behind the map edge) does
        // not emit a strip until the viewport crosses the map's leading edge.
        let mut behind = plain_frame(160, 64, 1, 1.0);
        behind.reposition(region(4, 0, 160, 64).unwrap()).unwrap();
        assert!(behind.leading_strip(0.05).is_none());
        let mut edge = plain_frame(160, 64, 1, 1.0);
        edge.reposition(region(0, 0, 160, 64).unwrap()).unwrap();
        edge.offset = [0.01, 0.0];
        assert!(edge.leading_strip(0.0).is_some());
    }

    #[test]
    fn typing_advances_map_by_disjoint_strips_without_growing_it() {
        for direction in [-1, 1] {
            let mut source = Backdrop::default();
            source.synthetic(160, 64, true);
            let frame = source.frame.as_mut().unwrap();
            let size = frame.colors.len();
            let mut last = frame.area;
            let mut reads = 0;
            for step in 1..=512 {
                let area = region(step * direction, 0, 160, 64).unwrap();
                let before = frame.offset[0];
                assert_eq!(frame.reposition(area), Some(true));
                if let Some(strip) = frame.leading_strip(before) {
                    assert!(!overlaps(last, strip));
                    let width = strip.right - strip.left;
                    let cols = width as usize;
                    let rows = 64usize;
                    let built = Frame {
                        area: strip,
                        cols,
                        rows,
                        cell: 1,
                        colors: vec![[5, 10, 20, 0]; cols * rows],
                        offset: [0., 0.],
                        captured_at: 0,
                        px_per_unit: 1.0,
                        retention: 1.0,
                        stats: FrameStats::NEUTRAL,
                    };
                    assert!(frame.extend(area, built, 0));
                    reads += 1;
                }
                assert_eq!(frame.colors.len(), size);
                assert!(frame.sample(0.1, 0.5).is_some() && frame.sample(0.9, 0.5).is_some());
                last = area;
            }
            // With 1:1 cells a strip is ceil(move)+4 cells (~5 px), so a
            // 512 px travel refreshes ~100 times instead of the old ~20
            // coarse-grid strips. The map size itself never grows.
            assert!((1..200).contains(&reads));
            assert_eq!(frame.sample(0.5, 0.5), Some(([20., 10., 5.], 1.)));
        }
    }

    #[test]
    fn extend_shifts_map_by_whole_cells_when_cell_is_larger() {
        let mut frame = plain_frame(8, 4, 2, 2.0);
        frame.reposition(region(2, 0, 16, 8).unwrap()).unwrap();
        let strip = Frame {
            area: rect(16, 0, 4, 8).unwrap(),
            cols: 2,
            rows: 4,
            cell: 2,
            colors: vec![[1, 2, 3, 0]; 8],
            offset: [0., 0.],
            captured_at: 0,
            px_per_unit: 2.0,
            retention: 1.0,
            stats: FrameStats::NEUTRAL,
        };
        assert!(frame.extend(region(2, 0, 16, 8).unwrap(), strip, 500));
        assert_eq!(frame.area.left, 4);
        assert_eq!(frame.area.right - frame.area.left, 16);
        assert_eq!(frame.captured_at, 500);
        assert_eq!(frame.colors.len(), 32);
        // The new 2-cell strip occupies the trailing (rightmost) columns.
        assert_eq!(frame.colors[0], [10, 20, 30, 0]);
        assert_eq!(frame.colors[frame.cols - 1], [1, 2, 3, 0]);
    }

    #[test]
    fn real_color_band_is_bent_into_the_bevel_unless_disabled() {
        use crate::glass::{Lens, Motion, Palette};
        let mut source = Backdrop::default();
        source.synthetic(480, 192, true);
        let frame = source.frame.as_mut().unwrap();
        for (i, px) in frame.colors.iter_mut().enumerate() {
            // The 1:1 map uses physical rows (192 high, not the old 28-row
            // coarse grid). The unsampled point at screen row 52 is still
            // black while the bent lens samples land near row 66 in the band.
            *px = if i / frame.cols >= 60 {
                [0, 0, 255, 0]
            } else {
                [0; 4]
            };
        }
        // At x=240, y=52 the original red band has not started yet.
        assert_eq!(frame.sample(0.5, 52.5 / 192.).unwrap().0, [0.; 3]);
        let mut lens = Lens {
            w: 480,
            h: 192,
            pad: 48,
            height: 96,
            center: 108.,
            width: 108.,
            cap_h: 78.,
            motion: Motion::default(),
            palette: Palette::preset(true, 0),
        };
        let render = |lens: &Lens, backdrop: Option<&Frame>| {
            let mut buf = vec![0; 480 * 192 * 4];
            lens.draw(&mut buf, &vec![0; 384 * 96], backdrop);
            buf
        };
        let refracted = render(&lens, Some(frame));
        let flat = render(&lens, None);
        let index = (52 * 480 + 240) * 4;
        assert!(refracted[index + 2] > refracted[index] + 32);
        lens.palette.refract = false;
        assert_eq!(render(&lens, Some(frame)), flat);
        lens.palette.refract = true;
        lens.palette.solid = true;
        assert_eq!(render(&lens, Some(frame)), render(&lens, None));
    }

    #[test]
    fn expired_frame_uses_clean_live_material_and_zero_retention_matches_fallback() {
        use crate::glass::{Lens, Motion, Palette};
        let mut backdrop = Backdrop::default();
        backdrop.frame = Some(synthetic_frame_at(160, 64, true, 1000, 1.0));
        let lens = Lens {
            w: 160,
            h: 64,
            pad: 16,
            height: 32,
            center: 37.,
            width: 36.,
            cap_h: 26.,
            motion: Motion::default(),
            palette: Palette::preset(true, 0),
        };
        let render = |frame: Option<&Frame>| {
            let mut buf = vec![0; 160 * 64 * 4];
            lens.draw(&mut buf, &vec![0; 128 * 32], frame);
            buf
        };
        let flat = render(None);
        let fresh = render(backdrop.frame());
        assert_ne!(fresh, flat);
        let mut f = synthetic_frame_at(160, 64, true, 1000, 1.0);
        f.set_retention(0.0);
        assert_eq!(render(Some(&f)), flat);
        assert!(backdrop.expire(1000 + FRAME_TTL_MS));
        assert!(backdrop.frame().is_none());
        assert_eq!(render(backdrop.frame()), flat);
        assert_ne!(render(backdrop.frame()), fresh);
    }

    #[test]
    fn gdi_sampling_from_synthetic_device_context() {
        // Exercise the production GDI path with only an in-memory test pattern.
        let map = memory_map(160, 64, |x, _| {
            if x < 80 {
                [30, 80, 200, 0]
            } else {
                [150, 70, 10, 0]
            }
        });
        assert_eq!(map.cell, 1);
        assert_eq!(map.sample(0.25, 0.5), Some(([200., 80., 30.], 1.)));
        assert_eq!(map.sample(0.75, 0.5), Some(([10., 70., 150.], 1.)));
        // With 1:1 cells the boundary is BitBlt/SRCCOPY plus bilinear lookup:
        // an exact midpoint with no driver-dependent HALFTONE kernel.
        let ([r, g, b], a) = map.sample(0.5, 0.5).unwrap();
        assert!(
            (r - 105.0).abs() < 3.0 && (g - 75.0).abs() < 3.0 && (b - 90.0).abs() < 3.0,
            "midpoint was ({r}, {g}, {b})"
        );
        assert_eq!(a, 1.);
    }
}
