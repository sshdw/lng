//! One coarse color map behind the pill. Sample before showing the overlay,
//! or at a new location that doesn't intersect it. For continuous typing,
//! slide the map and sample just an exposed strip ahead of its advancing edge.
use crate::switch_layout::{active_owner, FocusOwner};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowDisplayAffinity, GetWindowRect, IsWindowVisible,
};

#[derive(Default)]
pub struct Backdrop {
    owner: Option<FocusOwner>,
    last: Option<u64>,
    frame: Option<Frame>,
}

pub struct Frame {
    area: RECT,
    cols: usize,
    rows: usize,
    // BGRX, already downsampled by GDI. No raw desktop screenshot.
    colors: Vec<[u8; 4]>,
    offset: [f32; 2],
}

fn overlaps(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.top < b.bottom && b.left < a.right && b.top < a.bottom
}

fn region(x: i32, y: i32, w: i32, h: i32) -> Option<RECT> {
    if !(8..=2048).contains(&w) || !(8..=384).contains(&h) {
        return None;
    }
    Some(RECT {
        left: x,
        top: y,
        right: x.checked_add(w)?,
        bottom: y.checked_add(h)?,
    })
}

impl Backdrop {
    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// True when the presenter needs to recompose its cached surface.
    pub fn prepare(
        &mut self,
        pill: HWND,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        now: u64,
        enabled: bool,
    ) -> bool {
        let had_frame = self.frame.is_some();
        let Some((area, owner)) = region(x, y, w, h).zip(active_owner()).filter(|(_, o)| {
            enabled && !pill.0.is_null() && o.window() == unsafe { GetForegroundWindow() }
        }) else {
            self.clear();
            return had_frame;
        };
        if self.owner != Some(owner) {
            self.clear();
            self.owner = Some(owner);
        }
        if let Some(frame) = self.frame.as_mut() {
            let before = frame.offset[0];
            if let Some(updated) = frame.reposition(area) {
                if updated {
                    if let Some(strip) = frame.leading_strip(before) {
                        if let Some(colors) = sample_uncovered(pill, owner, strip) {
                            frame.extend(area, colors);
                        }
                    }
                }
                return updated;
            }
            self.frame = None;
        }
        // No timers, no continuous reads even when a gesture is animated.
        if self.last.is_some_and(|t| now.saturating_sub(t) < 160) {
            return had_frame;
        }
        self.last = Some(now);
        self.frame = sample_uncovered(pill, owner, area);
        had_frame || self.frame.is_some()
    }
}

fn sample_uncovered(pill: HWND, owner: FocusOwner, area: RECT) -> Option<Frame> {
    unsafe {
        if IsWindowVisible(pill).as_bool() {
            let mut current = RECT::default();
            if GetWindowRect(pill, &mut current).is_err() || overlaps(area, current) {
                return None;
            }
        }
        let mut affinity = 0;
        if GetWindowDisplayAffinity(owner.window(), &mut affinity).is_ok() && affinity != 0 {
            return None;
        }
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool()
            || area.left < info.rcMonitor.left
            || area.top < info.rcMonitor.top
            || area.right > info.rcMonitor.right
            || area.bottom > info.rcMonitor.bottom
        {
            return None;
        }
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let map = read_map(screen, area);
        let _ = ReleaseDC(None, screen);
        map.filter(|_| GetForegroundWindow() == owner.window() && active_owner() == Some(owner))
    }
}

impl Frame {
    /// Fill the next few color cells in a single read. This stays inside a
    /// shadow-pad's distance of the new DIB and amortizes single-pixel moves.
    fn leading_strip(&self, before: f32) -> Option<RECT> {
        let [dx, dy] = self.offset;
        if dy.abs() > 0.16 || dx * (dx - before) <= 0. || self.cols < 16 {
            return None;
        }
        let w = self.area.right - self.area.left;
        let h = self.area.bottom - self.area.top;
        let count = (dx.abs() * self.cols as f32).ceil() as i32 + 4;
        let width = (count * w + self.cols as i32 / 2) / self.cols as i32;
        if width >= w {
            return None;
        }
        let left = if dx > 0. {
            self.area.right
        } else {
            self.area.left.checked_sub(width)?
        };
        region(left, self.area.top, width, h)
    }

    fn extend(&mut self, viewport: RECT, strip: Frame) {
        let n = strip.cols;
        if strip.rows != self.rows || n >= self.cols {
            return;
        }
        let dx = strip.area.right - strip.area.left;
        let moving_right = strip.area.left == self.area.right;
        let shift = if moving_right { dx } else { -dx };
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
        self.reposition(viewport);
    }

    fn reposition(&mut self, area: RECT) -> Option<bool> {
        let w = self.area.right - self.area.left;
        let h = self.area.bottom - self.area.top;
        if !overlaps(self.area, area) || w != area.right - area.left || h != area.bottom - area.top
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
        Some((color, (distance / 3.).min(1.)))
    }
}

fn grid(area: RECT) -> (i32, i32) {
    let h = area.bottom - area.top;
    let w = area.right - area.left;
    let rows = (h / 2).min(28);
    let cols = ((w * rows + h / 2) / h).clamp(4, 256);
    (cols, rows)
}

// All handles belong to this invocation. Only the coarse color map survives.
unsafe fn read_map(src: HDC, area: RECT) -> Option<Frame> {
    let (cols, rows) = grid(area);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cols,
            biHeight: -rows,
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
            if !bits.is_null()
                && SetStretchBltMode(dst, HALFTONE) != 0
                && SetBrushOrgEx(dst, 0, 0, None).as_bool()
                && StretchBlt(
                    dst,
                    0,
                    0,
                    cols,
                    rows,
                    Some(src),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SRCCOPY,
                )
                .as_bool()
                && GdiFlush().as_bool()
            {
                let cells =
                    std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (rows * cols) as usize);
                result = Some(Frame {
                    area,
                    cols: cols as usize,
                    rows: rows as usize,
                    colors: cells.to_vec(),
                    offset: [0., 0.],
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
        let frame = read_map(src, area);
        SelectObject(src, prev);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(src);
        frame.unwrap()
    }
}

#[cfg(test)]
impl Backdrop {
    pub(crate) fn synthetic(&mut self, w: i32, h: i32, dark: bool) {
        self.frame = Some(memory_map(w, h, |x, y| {
            let [r, g, b] = synthetic_rgb(
                (x as f32 + 0.5) / w as f32,
                (y as f32 + 0.5) / h as f32,
                dark,
            );
            [b, g, r, 0]
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(source.prepare(HWND::default(), 0, 0, 160, 64, 0, false));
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
        assert!(grid(region(0, 0, 2048, 384).unwrap()).0 <= 256);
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
                    let (cols, rows) = grid(strip);
                    frame.extend(
                        area,
                        Frame {
                            area: strip,
                            cols: cols as usize,
                            rows: rows as usize,
                            colors: vec![[5, 10, 20, 0]; (cols * rows) as usize],
                            offset: [0., 0.],
                        },
                    );
                    reads += 1;
                }
                assert_eq!(frame.colors.len(), size);
                assert!(frame.sample(0.1, 0.5).is_some() && frame.sample(0.9, 0.5).is_some());
                last = area;
            }
            assert!((1..64).contains(&reads));
            assert_eq!(frame.sample(0.5, 0.5), Some(([20., 10., 5.], 1.)));
        }
    }

    #[test]
    fn real_color_band_is_bent_into_the_bevel_unless_disabled() {
        use crate::glass::{Lens, Motion, Palette};
        let mut source = Backdrop::default();
        source.synthetic(480, 192, true);
        let frame = source.frame.as_mut().unwrap();
        for (i, px) in frame.colors.iter_mut().enumerate() {
            *px = if i / frame.cols >= 9 {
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
    fn gdi_downsampling_from_synthetic_device_context() {
        // Exercise the production GDI path with only an in-memory test pattern.
        let map = memory_map(160, 64, |x, _| {
            if x < 80 {
                [30, 80, 200, 0]
            } else {
                [150, 70, 10, 0]
            }
        });
        assert_eq!(map.sample(0.25, 0.5), Some(([200., 80., 30.], 1.)));
        assert_eq!(map.sample(0.75, 0.5), Some(([10., 70., 150.], 1.)));
        // HALFTONE's edge kernel and rounding vary between GDI drivers.
        let ([r, g, b], a) = map.sample(0.5, 0.5).unwrap();
        assert!(
            (75.0..135.0).contains(&r) && (70.0..80.0).contains(&g) && (65.0..115.0).contains(&b)
        );
        assert_eq!(a, 1.);
    }
}
