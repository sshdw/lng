//! Offline preview driver for `tools/render_preview/render_preview.py`.
//!
//! The script copies the repository's real `src/glass.rs` and `src/backdrop.rs`
//! into a temporary crate beside this file, plus the v8.1 `src/glass.rs`
//! extracted from `git show main:src/glass.rs`. Only the Windows registry/GDI
//! symbols used by non-rendering helpers and backdrops are stubbed. The
//! `render_previews` test below executes the real `Lens::draw`, `Palette`,
//! `synthetic_rgb`, `synthetic_frame`, and `Backdrop::expire` code.

#![allow(dead_code)]

pub mod accent {
    #[derive(Clone, Copy)]
    pub struct Rgb {
        pub r: u8,
        pub g: u8,
        pub b: u8,
    }
    pub fn relative_luminance(rgb: Rgb) -> f64 {
        fn linear(channel: u8) -> f64 {
            let c = channel as f64 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
    }
    pub fn capsule_text_is_black(rgb: Rgb) -> bool {
        let accent = relative_luminance(rgb);
        let lighter = 1.0_f64.max(accent);
        let darker = 1.0_f64.min(accent);
        (lighter + 0.05) / (darker + 0.05) < 4.5
    }
}

pub mod switch_layout {
    use windows::Win32::Foundation::HWND;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FocusOwner {
        pub hwnd: isize,
        pub epoch: u64,
    }
    impl FocusOwner {
        pub(crate) fn window(self) -> HWND {
            HWND(self.hwnd as *mut std::ffi::c_void)
        }
    }
    pub fn active_owner() -> Option<FocusOwner> {
        None
    }
}

#[path = "glass.rs"]
pub mod glass;
#[path = "v81_glass.rs"]
pub mod glass_v81;
#[path = "backdrop.rs"]
pub mod backdrop;

#[cfg(test)]
mod preview {
    use super::backdrop::{synthetic_rgb, Backdrop, Frame, FRAME_TTL_MS};
    use super::{glass, glass_v81};
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    const FACTOR: usize = 2;

    #[derive(Clone, Copy)]
    struct Seg {
        x: usize,
        w: usize,
    }

    #[derive(Clone)]
    struct Geometry {
        dpi: u32,
        w: usize,
        h: usize,
        pad: usize,
        height: usize,
        body_w: usize,
        segs: [Seg; 3],
        center: f32,
        width: f32,
        cap_h: f32,
    }

    fn px(logical: i32, dpi: u32) -> usize {
        ((i64::from(logical) * i64::from(dpi) + 48) / 96) as usize
    }

    // Same metrics and three-label body layout as the Presenter for widths
    // 20, 20, 20 logical pixels at 96 DPI, scaled with pill_geom::px.
    fn geometry(dpi: u32) -> Geometry {
        let outer_h = px(32, dpi);
        let capsule_h = px(26, dpi);
        let pad_x = px(10, dpi);
        let gap = px(6, dpi);
        let inset = px(3, dpi);
        let shadow_pad = px(16, dpi);
        let text_w = px(20, dpi);
        let seg_w = text_w + 2 * pad_x;
        let mut x = inset;
        let mut segs = [Seg { x: 0, w: 0 }; 3];
        for (i, seg) in segs.iter_mut().enumerate() {
            if i > 0 {
                x += gap;
            }
            *seg = Seg { x, w: seg_w };
            x += seg_w;
        }
        let body_w = x + inset;
        let w = body_w + 2 * shadow_pad;
        let h = outer_h + 2 * shadow_pad;
        let left = shadow_pad + segs[0].x;
        Geometry {
            dpi,
            w,
            h,
            pad: shadow_pad,
            height: outer_h,
            body_w,
            segs,
            center: (left as f32) + (seg_w as f32) * 0.5,
            width: seg_w as f32,
            cap_h: capsule_h as f32,
        }
    }

    fn glyph(ch: char) -> [u8; 7] {
        match ch {
            'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
            'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
            'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
            'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
            'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
            _ => [0; 7],
        }
    }

    fn glyphs_for(geo: &Geometry, factor: usize) -> Vec<u8> {
        let bw = geo.body_w * factor;
        let gh = geo.height * factor;
        let mut buf = vec![0u8; bw * gh];
        let scale = geo.dpi as f32 / 96.0;
        let dot = ((1.5 * scale * factor as f32).round() as usize).max(1);
        for (i, label) in ["EN", "RU", "KZ"].iter().enumerate() {
            let seg = geo.segs[i];
            let total_w = (5 + 1 + 5) * dot;
            let total_h = 7 * dot;
            let x_base = seg.x * factor + (seg.w * factor).saturating_sub(total_w) / 2;
            let y_base = (gh.saturating_sub(total_h)) / 2;
            for (ci, ch) in label.chars().enumerate() {
                let pat = glyph(ch);
                for (row, bits) in pat.iter().enumerate() {
                    for col in 0..5 {
                        if bits & (1 << (4 - col)) != 0 {
                            let x0 = x_base + (ci * 6 + col) * dot;
                            let y0 = y_base + row * dot;
                            for yy in 0..dot {
                                for xx in 0..dot {
                                    let x = x0 + xx;
                                    let y = y0 + yy;
                                    if x < bw && y < gh {
                                        buf[y * bw + x] = 255;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        buf
    }

    fn resolve_2x(src: &[u8], w: usize, h: usize) -> Vec<u8> {
        let mut dst = vec![0u8; w * h * 4];
        let sw = w * 2;
        for y in 0..h {
            for x in 0..w {
                for k in 0..4 {
                    let i = ((2 * y) * sw + 2 * x) * 4 + k;
                    let value = src[i] as u16
                        + src[i + 4] as u16
                        + src[i + sw * 4] as u16
                        + src[i + sw * 4 + 4] as u16;
                    dst[(y * w + x) * 4 + k] = ((value + 2) >> 2) as u8;
                }
            }
        }
        dst
    }

    fn render_v9(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> Vec<u8> {
        let f = FACTOR;
        let lens = glass::Lens {
            w: geo.w * f,
            h: geo.h * f,
            pad: geo.pad * f,
            height: geo.height * f,
            center: geo.center * f as f32,
            width: geo.width * f as f32,
            cap_h: geo.cap_h * f as f32,
            motion: glass::Motion::default(),
            palette: glass::Palette::preset(dark, 0),
        };
        let glyphs = glyphs_for(geo, f);
        let mut src = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut src, &glyphs, frame);
        resolve_2x(&src, geo.w, geo.h)
    }

    fn render_v81(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> Vec<u8> {
        let f = FACTOR;
        let lens = glass_v81::Lens {
            w: geo.w * f,
            h: geo.h * f,
            pad: geo.pad * f,
            height: geo.height * f,
            center: geo.center * f as f32,
            width: geo.width * f as f32,
            cap_h: geo.cap_h * f as f32,
            motion: glass_v81::Motion::default(),
            palette: glass_v81::Palette::preset(dark, 0),
        };
        let glyphs = glyphs_for(geo, f);
        let mut src = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut src, &glyphs, frame);
        resolve_2x(&src, geo.w, geo.h)
    }

    // BGRA background matching backdrop::synthetic_rgb used by the Frame.
    fn stripe_bg(w: usize, h: usize, dark: bool) -> Vec<[u8; 3]> {
        let mut bg = vec![[0u8; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let v = (y as f32 + 0.5) / h as f32;
                let [r, g, b] = synthetic_rgb(u, v, dark);
                bg[y * w + x] = [b, g, r];
            }
        }
        bg
    }

    // Distinct deterministic background used to illustrate stale captured
    // pixels after the desktop content changed.
    fn checker_bg(w: usize, h: usize) -> Vec<[u8; 3]> {
        let cell = (h / 8).max(4);
        let mut bg = vec![[0u8; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let on = ((x / cell) + (y / cell)) % 2 == 0;
                let [r, g, b] = if on { [238, 242, 248] } else { [28, 34, 48] };
                bg[y * w + x] = [b, g, r];
            }
        }
        bg
    }

    fn composite_over(bgra: &mut [u8], bg: &[[u8; 3]]) {
        for (px, back) in bgra.chunks_exact_mut(4).zip(bg) {
            for k in 0..3 {
                let add = ((u16::from(255 - px[3]) * u16::from(back[k]) + 127) / 255) as u8;
                px[k] = px[k].saturating_add(add);
            }
            px[3] = 255;
        }
    }

    fn surface(geo: &Geometry, dark: bool, frame: Option<&Frame>, bg: &[[u8; 3]]) -> Vec<u8> {
        let mut px = render_v9(geo, dark, frame);
        composite_over(&mut px, bg);
        px
    }

    fn surface_v81(geo: &Geometry, dark: bool, frame: Option<&Frame>, bg: &[[u8; 3]]) -> Vec<u8> {
        let mut px = render_v81(geo, dark, frame);
        composite_over(&mut px, bg);
        px
    }

    fn diff_stats(a: &[u8], b: &[u8]) -> (usize, u8) {
        let mut pixels = 0usize;
        let mut max_delta = 0u8;
        for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
            let mut changed = false;
            for k in 0..3 {
                let d = pa[k].abs_diff(pb[k]);
                if d > 0 {
                    changed = true;
                    max_delta = max_delta.max(d);
                }
            }
            if changed {
                pixels += 1;
            }
        }
        (pixels, max_delta)
    }

    fn write_panel(
        dir: &PathBuf,
        manifest: &mut String,
        key: &str,
        w: usize,
        h: usize,
        bgra: &[u8],
    ) {
        assert_eq!(bgra.len(), w * h * 4);
        let file = format!("{key}.bgra");
        fs::write(dir.join(&file), bgra).unwrap();
        manifest.push_str(&format!("{key} {w} {h} {file}\n"));
    }

    #[test]
    fn render_previews() {
        let out = PathBuf::from(env::var("PREVIEW_OUT").expect("PREVIEW_OUT must point at a directory"));
        fs::create_dir_all(&out).unwrap();
        let mut manifest = String::new();
        let mut measurements = String::new();

        let geo150 = geometry(144);

        // (a) and (b): 150% DPI dark/light stripe, off/on, v8.1 and v9.
        for dark in [true, false] {
            let tone = if dark { "dark" } else { "light" };
            let bg = stripe_bg(geo150.w, geo150.h, dark);
            let mut backdrop = Backdrop::default();
            backdrop.synthetic(geo150.w as i32, geo150.h as i32, dark);
            let frame = backdrop.frame().expect("synthetic backdrop frame");
            let off = surface(&geo150, dark, None, &bg);
            let on = surface(&geo150, dark, Some(frame), &bg);
            let old = surface_v81(&geo150, dark, Some(frame), &bg);
            write_panel(&out, &mut manifest, &format!("v9_off_{tone}"), geo150.w, geo150.h, &off);
            write_panel(&out, &mut manifest, &format!("v9_on_{tone}"), geo150.w, geo150.h, &on);
            write_panel(&out, &mut manifest, &format!("v81_on_{tone}"), geo150.w, geo150.h, &old);
            measurements.push_str(&format!(
                "refraction_diff_pixels_{tone}={} max_delta={}\n",
                diff_stats(&off, &on).0,
                diff_stats(&off, &on).1
            ));
            measurements.push_str(&format!(
                "v81_vs_v9_diff_pixels_{tone}={} max_delta={}\n",
                diff_stats(&old, &on).0,
                diff_stats(&old, &on).1
            ));
        }

        // (c) DPI series at 100/125/150/200%.
        for dpi in [96u32, 120, 144, 192] {
            let geo = geometry(dpi);
            let bg = stripe_bg(geo.w, geo.h, true);
            let mut backdrop = Backdrop::default();
            backdrop.synthetic(geo.w as i32, geo.h as i32, true);
            let frame = backdrop.frame().expect("synthetic backdrop frame");
            let px = surface(&geo, true, Some(frame), &bg);
            write_panel(
                &out,
                &mut manifest,
                &format!("dpi_{dpi}"),
                geo.w,
                geo.h,
                &px,
            );
            measurements.push_str(&format!(
                "geometry_dpi_{dpi}={}x{} pad={} height={} body_w={} cap_h={}\n",
                geo.w, geo.h, geo.pad, geo.height, geo.body_w, geo.cap_h
            ));
        }

        // (d) Fresh backdrop vs TTL-expired live fallback on unchanged and
        // changed backgrounds, using the real Backdrop expiry path.
        let bg_stripe = stripe_bg(geo150.w, geo150.h, true);
        let bg_checker = checker_bg(geo150.w, geo150.h);
        let mut backdrop = Backdrop::default();
        backdrop.synthetic(geo150.w as i32, geo150.h as i32, true);
        let deadline = backdrop.next_deadline().expect("frame deadline");
        let fresh_frame = backdrop.frame().expect("fresh frame");
        let fresh_same = surface(&geo150, true, Some(fresh_frame), &bg_stripe);
        let stale_changed = surface(&geo150, true, Some(fresh_frame), &bg_checker);
        // Expire at exactly the TTL deadline through the real Backdrop API.
        let expired = backdrop.expire(deadline);
        assert!(expired, "frame must expire at TTL");
        assert!(backdrop.frame().is_none(), "expired frame must be dropped");
        let fallback_same = surface(&geo150, true, backdrop.frame(), &bg_stripe);
        let fallback_changed = surface(&geo150, true, backdrop.frame(), &bg_checker);
        let plain_changed = surface(&geo150, true, None, &bg_checker);
        assert_eq!(
            fallback_changed, plain_changed,
            "expired fallback must be byte-identical to clean live material"
        );
        write_panel(&out, &mut manifest, "fresh_same", geo150.w, geo150.h, &fresh_same);
        write_panel(&out, &mut manifest, "fallback_same", geo150.w, geo150.h, &fallback_same);
        write_panel(&out, &mut manifest, "stale_changed", geo150.w, geo150.h, &stale_changed);
        write_panel(&out, &mut manifest, "fallback_changed", geo150.w, geo150.h, &fallback_changed);

        let (fresh_expired_px, _) = diff_stats(&fresh_same, &fallback_same);
        let (stale_px, stale_max) = diff_stats(&stale_changed, &plain_changed);
        let (fallback_px, fallback_max) = diff_stats(&fallback_changed, &plain_changed);
        measurements.push_str(&format!("frame_ttl_ms={FRAME_TTL_MS}\n"));
        measurements.push_str(&format!("fresh_vs_expired_diff_pixels={fresh_expired_px}\n"));
        measurements.push_str(&format!(
            "stale_vs_live_changed_bg_diff_pixels={stale_px} max_delta={stale_max}\n"
        ));
        measurements.push_str(&format!(
            "expired_fallback_vs_live_changed_bg_diff_pixels={fallback_px} max_delta={fallback_max}\n"
        ));

        fs::write(out.join("manifest.txt"), manifest).unwrap();
        fs::write(out.join("measurements.txt"), &measurements).unwrap();
        println!("{measurements}");
    }
}
