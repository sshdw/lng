pub fn px(logical: i32, dpi: u32) -> i32 {
    if logical <= 0 {
        return logical;
    }
    let scaled = (logical as i64) * (dpi as i64) + 48;
    (scaled / 96) as i32
}

pub fn ease_out_cubic(t: f64) -> f64 {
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

pub fn place(input: &PlaceInput) -> (i32, i32) {
    let (body_w, body_h) = input.pill_body;
    let pad = input.shadow_pad;
    let win_w = body_w.saturating_add(pad.saturating_mul(2));
    let win_h = body_h.saturating_add(pad.saturating_mul(2));

    let center_x = if input.cursor_fallback {
        input.anchor.x
    } else {
        input.anchor.x + input.anchor.w / 2
    };
    let window_x = center_x - body_w / 2 - pad;

    let above_body_bottom = input.anchor.y - input.gap;
    let above_y = above_body_bottom - body_h - pad;
    let below_body_y = if input.cursor_fallback {
        input.anchor.y + input.gap
    } else {
        input.anchor.y + input.anchor.h + input.gap
    };
    let below_y = below_body_y - pad;

    let work = &input.work;
    let fits_y = |y: i32| y >= work.y && y.saturating_add(win_h) <= work.y.saturating_add(work.h);
    let mut window_y = if fits_y(above_y) { above_y } else { below_y };
    if !fits_y(window_y) {
        window_y = clamp_axis(window_y, win_h, work.y, work.h);
    }
    let window_x = clamp_axis(window_x, win_w, work.x, work.w);
    (window_x, window_y)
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
    let w = f64::from(pill.w);
    let h = f64::from(pill.h);
    let px = f64::from(x) + 0.5 - f64::from(pill.x);
    let py = f64::from(y) + 0.5 - f64::from(pill.y);
    if px < 0.0 || px >= w || py < 0.0 || py >= h { return None; }
    let ry = h * 0.5;
    let rx = ry.min(w * 0.5);
    let dx = (px - px.clamp(rx, w - rx)) / rx;
    let dy = (py - ry) / ry;
    if dx * dx + dy * dy > 1.0 { return None; }
    segs.iter().find(|seg| x >= seg.x0 && x < seg.x1).map(|seg| seg.index)
}

fn clamp_axis(origin: i32, size: i32, work_origin: i32, work_size: i32) -> i32 {
    if origin < work_origin {
        return work_origin;
    }
    let max_origin = work_origin.saturating_add(work_size).saturating_sub(size);
    if origin > max_origin {
        max_origin
    } else {
        origin
    }
}

fn point_in_pill(x: i32, y: i32, pill: Rect) -> bool {
    if pill.w <= 0 || pill.h <= 0 {
        return false;
    }
    let radius = pill.h / 2;
    if radius <= 0 {
        return false;
    }
    let x64 = x as i64;
    let y64 = y as i64;
    let radius64 = radius as i64;
    let cy = pill.y as i64 + radius64;
    let left_cx = pill.x as i64 + radius64;
    let right_cx = pill.x as i64 + pill.w as i64 - radius64;
    let r2 = radius64 * radius64;
    let in_circle = |cx: i64| {
        let dx = x64 - cx;
        let dy = y64 - cy;
        dx * dx + dy * dy <= r2
    };
    if right_cx < left_cx {
        return in_circle(pill.x as i64 + pill.w as i64 / 2);
    }
    if x64 < left_cx {
        in_circle(left_cx)
    } else if x64 > right_cx {
        in_circle(right_cx)
    } else {
        y64 >= pill.y as i64 && y64 <= pill.y as i64 + pill.h as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(anchor: Rect, gap: i32, cursor: bool) -> (i32, i32) {
        place(&PlaceInput {
            anchor,
            cursor_fallback: cursor,
            pill_body: (120, 32),
            shadow_pad: 12,
            work: Rect {
                x: 4,
                y: 4,
                w: 1912,
                h: 1072,
            },
            gap,
        })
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
}
