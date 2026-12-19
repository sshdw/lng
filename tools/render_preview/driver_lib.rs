//! Offline preview driver for `tools/render_preview/render_preview.py`.
//!
//! The script copies the repository's real `src/glass.rs` and `src/backdrop.rs`
//! into a temporary crate beside this file, plus the v8.1 `src/glass.rs`
//! (pinned tag) and v9 `src/glass.rs` (pinned release tag) extracted with
//! `git show`. Only the Windows registry/GDI symbols used by non-rendering
//! helpers and backdrops are stubbed. The `render_previews` test below
//! executes the real `Lens::draw`, `Palette`, `synthetic_rgb`,
//! `synthetic_frame_rgb`, and `Backdrop::expire` code.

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
#[path = "v9_glass.rs"]
pub mod glass_v9;
#[path = "backdrop.rs"]
pub mod backdrop;

#[cfg(test)]
mod preview {
    use super::backdrop::{self, synthetic_rgb, Backdrop, Frame, FRAME_TTL_MS, MAX_CELLS};
    use super::{glass, glass_v81, glass_v9};
    use std::env;
    use std::fs;
    use std::hint::black_box;
    use std::path::PathBuf;
    use std::time::Instant;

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

    /// Mirrors production `present::sample_factor`: 2x2 only for small
    /// controls (body_h <= 48 and w*h <= 32K) with a 512 KiB scratch cap,
    /// so 175% and 200% DPI render at 1x in both production and preview.
    fn sample_factor(w: usize, h: usize, body_h: usize) -> usize {
        if body_h <= 48 && w * h <= 32 * 1024 {
            2
        } else {
            1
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

    fn finish_scale(src: Vec<u8>, geo: &Geometry, factor: usize) -> Vec<u8> {
        if factor == 2 {
            resolve_2x(&src, geo.w, geo.h)
        } else {
            src
        }
    }

    fn render_current(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> Vec<u8> {
        let f = sample_factor(geo.w, geo.h, geo.height);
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
        finish_scale(src, geo, f)
    }

    fn render_v9(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> Vec<u8> {
        let f = sample_factor(geo.w, geo.h, geo.height);
        let lens = glass_v9::Lens {
            w: geo.w * f,
            h: geo.h * f,
            pad: geo.pad * f,
            height: geo.height * f,
            center: geo.center * f as f32,
            width: geo.width * f as f32,
            cap_h: geo.cap_h * f as f32,
            motion: glass_v9::Motion::default(),
            palette: glass_v9::Palette::preset(dark, 0),
        };
        let glyphs = glyphs_for(geo, f);
        let mut src = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut src, &glyphs, frame);
        finish_scale(src, geo, f)
    }

    fn render_v81(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> Vec<u8> {
        let f = sample_factor(geo.w, geo.h, geo.height);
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
        finish_scale(src, geo, f)
    }

    type RgbFn = fn(f32, f32) -> [u8; 3];

    fn stripe_fn(dark: bool) -> RgbFn {
        if dark {
            |u, v| synthetic_rgb(u, v, true)
        } else {
            |u, v| synthetic_rgb(u, v, false)
        }
    }

    // Deterministic saturated multi-hue gradient with crossing bands; exercises
    // chroma roll-off and dispersion without any external asset.
    fn colorful_rgb(u: f32, v: f32) -> [u8; 3] {
        let r = 127.5 + 127.5 * (u * 11.0 + 0.4).sin();
        let g = 127.5 + 127.5 * (v * 7.0 + u * 5.0 + 1.7).sin();
        let b = 127.5 + 127.5 * ((u + v) * 9.0 + 3.1).sin();
        [r as u8, g as u8, b as u8]
    }

    // Busy synthetic UI-like pattern: fine checker tiles, thin rules and
    // accent blocks, so adaptive busy tint and edge AA are stressed.
    fn patterned_rgb(u: f32, v: f32) -> [u8; 3] {
        let x = (u * 48.0).floor() as i32;
        let y = (v * 20.0).floor() as i32;
        let checker = (x + y) & 1 == 0;
        let mut c = if checker {
            [236, 240, 246]
        } else {
            [24, 30, 42]
        };
        if x % 7 == 0 || y % 5 == 0 {
            c = [64, 130, 220];
        }
        if x % 11 == 3 && y % 4 == 2 {
            c = [236, 120, 46];
        }
        if (x / 3 + y / 2) % 9 == 0 {
            c = [40, 190, 140];
        }
        c
    }

    fn checker_rgb(u: f32, v: f32) -> [u8; 3] {
        let on = ((u * 8.0).floor() as i32 + (v * 8.0).floor() as i32) % 2 == 0;
        if on {
            [238, 242, 248]
        } else {
            [28, 34, 48]
        }
    }

    // BGRA background matching a frame built from the same normalized function.
    fn bg_pixels(w: usize, h: usize, f: RgbFn) -> Vec<[u8; 3]> {
        let mut bg = vec![[0u8; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let v = (y as f32 + 0.5) / h as f32;
                let [r, g, b] = f(u, v);
                bg[y * w + x] = [b, g, r];
            }
        }
        bg
    }

    fn frame_for(geo: &Geometry, f: RgbFn) -> Frame {
        backdrop::synthetic_frame_rgb(
            geo.w as i32,
            geo.h as i32,
            f,
            1000,
            geo.dpi as f32 / 96.0,
        )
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

    fn surface_current(geo: &Geometry, dark: bool, frame: Option<&Frame>, bg: &[[u8; 3]]) -> Vec<u8> {
        let mut px = render_current(geo, dark, frame);
        composite_over(&mut px, bg);
        px
    }

    fn surface_v9(geo: &Geometry, dark: bool, frame: Option<&Frame>, bg: &[[u8; 3]]) -> Vec<u8> {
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
        assert_eq!(a.len(), b.len());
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

    fn srgb_luminance(c: [f64; 3]) -> f64 {
        fn linear(v: f64) -> f64 {
            let c = v / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
    }

    fn contrast_rgb(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (la, lb) = (srgb_luminance(a), srgb_luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    fn rgb_at(px: &[u8], i: usize) -> [f64; 3] {
        [px[i + 2] as f64, px[i + 1] as f64, px[i] as f64]
    }

    fn text_block(geo: &Geometry, factor: usize) -> (Vec<usize>, Vec<u8>, usize, usize) {
        let bw = geo.body_w * factor;
        let gh = geo.height * factor;
        let seg = geo.segs[0];
        let cx = ((seg.x + seg.w / 2) * factor).min(bw.saturating_sub(1));
        let cy = gh / 2;
        let rx = (seg.w * factor / 7).max(1);
        let ry = (gh / 9).max(1);
        let mut glyphs = vec![0u8; bw * gh];
        for y in cy.saturating_sub(ry)..(cy + ry).min(gh) {
            for x in cx.saturating_sub(rx)..(cx + rx).min(bw) {
                glyphs[y * bw + x] = 255;
            }
        }
        // Only resolved pixels whose full factor x factor sample footprint is
        // covered count as solid rendered text pixels.
        let lw = bw / factor;
        let lh = gh / factor;
        let mut indices = Vec::new();
        for gy in 0..lh {
            for gx in 0..lw {
                let full = (0..factor).all(|dy| {
                    (0..factor).all(|dx| glyphs[(gy * factor + dy) * bw + gx * factor + dx] == 255)
                });
                if full {
                    indices.push(gy * lw + gx);
                }
            }
        }
        assert!(!indices.is_empty());
        (indices, glyphs, bw, gh)
    }

    fn rendered_contrast_current(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> f64 {
        let f = sample_factor(geo.w, geo.h, geo.height);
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
        let (indices, glyphs, bw, gh) = text_block(geo, f);
        let empty = vec![0u8; bw * gh];
        let mut with = vec![0u8; lens.w * lens.h * 4];
        let mut without = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut with, &glyphs, frame);
        lens.draw(&mut without, &empty, frame);
        let with = finish_scale(with, geo, f);
        let without = finish_scale(without, geo, f);
        let lw = bw / f;
        let mut min_c = f64::INFINITY;
        for idx in indices {
            let gx = idx % lw;
            let gy = idx / lw;
            let i = ((gy + geo.pad) * geo.w + gx + geo.pad) * 4;
            assert_eq!(with[i + 3], 255, "opaque capsule text at {} dpi", geo.dpi);
            let c = contrast_rgb(rgb_at(&with, i), rgb_at(&without, i));
            if c < min_c {
                min_c = c;
            }
        }
        min_c
    }

    fn rendered_contrast_v9(geo: &Geometry, dark: bool, frame: Option<&Frame>) -> f64 {
        let f = sample_factor(geo.w, geo.h, geo.height);
        let lens = glass_v9::Lens {
            w: geo.w * f,
            h: geo.h * f,
            pad: geo.pad * f,
            height: geo.height * f,
            center: geo.center * f as f32,
            width: geo.width * f as f32,
            cap_h: geo.cap_h * f as f32,
            motion: glass_v9::Motion::default(),
            palette: glass_v9::Palette::preset(dark, 0),
        };
        let (indices, glyphs, bw, gh) = text_block(geo, f);
        let empty = vec![0u8; bw * gh];
        let mut with = vec![0u8; lens.w * lens.h * 4];
        let mut without = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut with, &glyphs, frame);
        lens.draw(&mut without, &empty, frame);
        let with = finish_scale(with, geo, f);
        let without = finish_scale(without, geo, f);
        let lw = bw / f;
        let mut min_c = f64::INFINITY;
        for idx in indices {
            let gx = idx % lw;
            let gy = idx / lw;
            let i = ((gy + geo.pad) * geo.w + gx + geo.pad) * 4;
            assert_eq!(with[i + 3], 255, "opaque capsule text at {} dpi", geo.dpi);
            let c = contrast_rgb(rgb_at(&with, i), rgb_at(&without, i));
            if c < min_c {
                min_c = c;
            }
        }
        min_c
    }

    // Alpha ramp across the left silhouette endpoint on the centre row of the
    // resolved window: how many physical pixels carry partial coverage.
    fn edge_ramp(px: &[u8], geo: &Geometry) -> (usize, u8) {
        let row = geo.h / 2;
        let alpha = |x: usize| px[(row * geo.w + x) * 4 + 3];
        let peak = (0..geo.w / 2).map(alpha).max().unwrap_or(0);
        let hit = (0..geo.w / 2).find(|&x| alpha(x) >= 128).unwrap_or(0);
        let start = hit.saturating_sub(8);
        let end = (hit + 8).min(geo.w / 2);
        let mut partial = 0usize;
        let mut max_step = 0u8;
        let mut step_base = alpha(start);
        for x in start..end {
            let a = alpha(x);
            if a > 64 && a < peak {
                partial += 1;
            }
            if (64..=peak).contains(&a) {
                max_step = max_step.max(a.abs_diff(step_base));
                step_base = a;
            }
        }
        (partial, max_step)
    }

    fn record_diff(
        measurements: &mut String,
        label: &str,
        a: &[u8],
        b: &[u8],
        require_nonzero: bool,
    ) -> (usize, u8) {
        let (pixels, max_delta) = diff_stats(a, b);
        measurements.push_str(&format!("{label}={pixels} max_delta={max_delta}\n"));
        if require_nonzero {
            assert!(pixels > 0, "{label} must differ (non-zero baseline check)");
        }
        (pixels, max_delta)
    }

    #[test]
    fn render_previews() {
        let out = PathBuf::from(env::var("PREVIEW_OUT").expect("PREVIEW_OUT must point at a directory"));
        fs::create_dir_all(&out).unwrap();
        let mut manifest = String::new();
        let mut measurements = String::new();
        let mut deterministic_checks = 0usize;

        let geo150 = geometry(144);

        // (a) 150% DPI stripe panels: refraction off/on and v8.1/v9 vs v10,
        // dark and light. Every current panel is rendered twice and compared.
        for dark in [true, false] {
            let tone = if dark { "dark" } else { "light" };
            let bg = bg_pixels(geo150.w, geo150.h, stripe_fn(dark));
            let frame = frame_for(&geo150, stripe_fn(dark));
            let off = surface_current(&geo150, dark, None, &bg);
            assert_eq!(
                off,
                surface_current(&geo150, dark, None, &bg),
                "live fallback render must be deterministic"
            );
            deterministic_checks += 1;
            let on = surface_current(&geo150, dark, Some(&frame), &bg);
            assert_eq!(
                on,
                surface_current(&geo150, dark, Some(&frame), &bg),
                "refracted render must be deterministic"
            );
            deterministic_checks += 1;
            let v81 = surface_v81(&geo150, dark, Some(&frame), &bg);
            assert_eq!(v81, surface_v81(&geo150, dark, Some(&frame), &bg));
            let v9 = surface_v9(&geo150, dark, Some(&frame), &bg);
            assert_eq!(v9, surface_v9(&geo150, dark, Some(&frame), &bg));
            write_panel(&out, &mut manifest, &format!("v10_off_{tone}"), geo150.w, geo150.h, &off);
            write_panel(&out, &mut manifest, &format!("v10_on_{tone}"), geo150.w, geo150.h, &on);
            write_panel(&out, &mut manifest, &format!("v81_on_{tone}"), geo150.w, geo150.h, &v81);
            write_panel(&out, &mut manifest, &format!("v9_on_{tone}"), geo150.w, geo150.h, &v9);
            record_diff(&mut measurements, &format!("refraction_diff_pixels_{tone}"), &off, &on, true);
            record_diff(&mut measurements, &format!("v81_vs_v10_diff_pixels_{tone}"), &v81, &on, true);
            record_diff(&mut measurements, &format!("v9_vs_v10_diff_pixels_{tone}"), &v9, &on, true);
        }

        // (b) Colorful and patterned synthetic backdrops at 150% DPI: live
        // fallback, v9 glass and v10 glass for dark and light palettes.
        for (name, f) in [
            ("colorful", colorful_rgb as RgbFn),
            ("patterned", patterned_rgb as RgbFn),
        ] {
            let bg = bg_pixels(geo150.w, geo150.h, f);
            let frame = frame_for(&geo150, f);
            for dark in [true, false] {
                let tone = if dark { "dark" } else { "light" };
                let off = surface_current(&geo150, dark, None, &bg);
                let on = surface_current(&geo150, dark, Some(&frame), &bg);
                assert_eq!(on, surface_current(&geo150, dark, Some(&frame), &bg));
                deterministic_checks += 1;
                let v9 = surface_v9(&geo150, dark, Some(&frame), &bg);
                let v81 = surface_v81(&geo150, dark, Some(&frame), &bg);
                write_panel(&out, &mut manifest, &format!("{name}_off_{tone}"), geo150.w, geo150.h, &off);
                write_panel(&out, &mut manifest, &format!("{name}_v10_{tone}"), geo150.w, geo150.h, &on);
                write_panel(&out, &mut manifest, &format!("{name}_v9_{tone}"), geo150.w, geo150.h, &v9);
                write_panel(&out, &mut manifest, &format!("{name}_v81_{tone}"), geo150.w, geo150.h, &v81);
                record_diff(
                    &mut measurements,
                    &format!("{name}_refraction_diff_pixels_{tone}"),
                    &off,
                    &on,
                    true,
                );
                record_diff(
                    &mut measurements,
                    &format!("{name}_v9_vs_v10_diff_pixels_{tone}"),
                    &v9,
                    &on,
                    true,
                );
                record_diff(
                    &mut measurements,
                    &format!("{name}_v81_vs_v10_diff_pixels_{tone}"),
                    &v81,
                    &on,
                    true,
                );
            }
        }

        // (c) DPI series at 100/125/150/175/200% using production's
        // supersampling policy (2x only for small controls).
        let expected_factors = [(96u32, 2usize), (120, 2), (144, 2), (168, 1), (192, 1)];
        for (dpi, expected_factor) in expected_factors {
            let geo = geometry(dpi);
            let f = sample_factor(geo.w, geo.h, geo.height);
            assert_eq!(
                f, expected_factor,
                "production supersampling policy at {dpi} dpi"
            );
            let bg = bg_pixels(geo.w, geo.h, stripe_fn(true));
            let frame = frame_for(&geo, stripe_fn(true));
            let px = surface_current(&geo, true, Some(&frame), &bg);
            assert_eq!(px, surface_current(&geo, true, Some(&frame), &bg));
            deterministic_checks += 1;
            write_panel(
                &out,
                &mut manifest,
                &format!("dpi_{dpi}"),
                geo.w,
                geo.h,
                &px,
            );
            measurements.push_str(&format!(
                "geometry_dpi_{dpi}={}x{} pad={} height={} body_w={} cap_h={} sample_factor={} resolve={}\n",
                geo.w, geo.h, geo.pad, geo.height, geo.body_w, geo.cap_h, f, f == 2
            ));
            measurements.push_str(&format!("supersample_dpi_{dpi}={f}\n"));
            for dark in [true, false] {
                let tone = if dark { "dark" } else { "light" };
                let c9 = rendered_contrast_v9(&geo, dark, Some(&frame));
                let c10 = rendered_contrast_current(&geo, dark, Some(&frame));
                measurements.push_str(&format!(
                    "rendered_contrast_v9_dpi_{dpi}_{tone}={c9:.3}\n"
                ));
                measurements.push_str(&format!(
                    "rendered_contrast_v10_dpi_{dpi}_{tone}={c10:.3}\n"
                ));
                assert!(c10 >= 4.5, "rendered contrast {c10} at {dpi} dpi {tone}");
            }
            let raw = render_current(&geo, true, None);
            let (partial, max_step) = edge_ramp(&raw, &geo);
            measurements.push_str(&format!(
                "edge_ramp_partial_px_dpi_{dpi}={partial} edge_ramp_max_step_dpi_{dpi}={max_step}\n"
            ));
            assert!((1..=8).contains(&partial), "edge AA ramp bounded at {dpi} dpi");
            assert!(max_step > 0);
        }

        // (d) Fresh backdrop vs TTL-expired live fallback on unchanged and
        // changed backgrounds, using the real Backdrop expiry path.
        let bg_stripe = bg_pixels(geo150.w, geo150.h, stripe_fn(true));
        let bg_checker = bg_pixels(geo150.w, geo150.h, checker_rgb);
        let mut backdrop = Backdrop::default();
        backdrop.synthetic(geo150.w as i32, geo150.h as i32, true);
        let deadline = backdrop.next_deadline().expect("frame deadline");
        let fresh_frame = backdrop.frame().expect("fresh frame");
        let fresh_same = surface_current(&geo150, true, Some(fresh_frame), &bg_stripe);
        let stale_changed = surface_current(&geo150, true, Some(fresh_frame), &bg_checker);
        // Expire at exactly the TTL deadline through the real Backdrop API.
        let expired = backdrop.expire(deadline);
        assert!(expired, "frame must expire at TTL");
        assert!(backdrop.frame().is_none(), "expired frame must be dropped");
        let fallback_same = surface_current(&geo150, true, backdrop.frame(), &bg_stripe);
        let fallback_changed = surface_current(&geo150, true, backdrop.frame(), &bg_checker);
        let plain_changed = surface_current(&geo150, true, None, &bg_checker);
        assert_eq!(
            fallback_changed, plain_changed,
            "expired fallback must be byte-identical to clean live material"
        );
        write_panel(&out, &mut manifest, "fresh_same", geo150.w, geo150.h, &fresh_same);
        write_panel(&out, &mut manifest, "fallback_same", geo150.w, geo150.h, &fallback_same);
        write_panel(&out, &mut manifest, "stale_changed", geo150.w, geo150.h, &stale_changed);
        write_panel(&out, &mut manifest, "fallback_changed", geo150.w, geo150.h, &fallback_changed);

        let (fresh_expired_px, _) = record_diff(
            &mut measurements,
            "fresh_vs_expired_diff_pixels",
            &fresh_same,
            &fallback_same,
            true,
        );
        assert!(fresh_expired_px > 0);
        let (stale_px, _) = record_diff(
            &mut measurements,
            "stale_vs_live_changed_bg_diff_pixels",
            &stale_changed,
            &plain_changed,
            true,
        );
        assert!(stale_px > 0);
        let (fallback_px, fallback_max) = record_diff(
            &mut measurements,
            "expired_fallback_vs_live_changed_bg_diff_pixels",
            &fallback_changed,
            &plain_changed,
            false,
        );
        assert_eq!(fallback_px, 0, "TTL fallback must match live material byte-for-byte");
        assert_eq!(fallback_max, 0);
        measurements.push_str(&format!("frame_ttl_ms={FRAME_TTL_MS}\n"));

        // (e) Boundedness measurements: synthetic render latency, live-stats
        // cost and analytical memory bounds (no live capture is involved).
        let perf_frame = frame_for(&geo150, stripe_fn(true));
        let iters = 20u32;
        let start = Instant::now();
        let mut sink = 0u64;
        for _ in 0..iters {
            let px = render_current(&geo150, true, Some(&perf_frame));
            sink = sink.wrapping_add(px[0] as u64 + px[px.len() / 2] as u64);
        }
        let total = start.elapsed();
        black_box(sink);
        let stats_start = Instant::now();
        let mut stats_sink = 0f32;
        for _ in 0..500 {
            // Age 400 ms: inside the fade window, so this exercises the
            // retention-weighted live-column statistics path, not the cache.
            let s = perf_frame.stats_at(1400);
            stats_sink += s.mean_luma + s.busy + s.chroma;
        }
        let stats_elapsed = stats_start.elapsed();
        black_box(stats_sink);
        let grid = backdrop::grid(geo150.w as i32, geo150.h as i32);
        let map_bytes = grid.cols * grid.rows * 4;
        let col_times_bytes = grid.cols * std::mem::size_of::<u64>();
        let dib_bytes = geo150.w * geo150.h * 4;
        let factor150 = sample_factor(geo150.w, geo150.h, geo150.height);
        let scratch_bytes = if factor150 == 2 { geo150.w * geo150.h * 4 * 4 } else { 0 };
        measurements.push_str(&format!("preview_render_iters={iters}\n"));
        measurements.push_str(&format!(
            "preview_render_total_us={}\n",
            total.as_micros()
        ));
        measurements.push_str(&format!(
            "preview_render_mean_us={}\n",
            total.as_micros() / u128::from(iters)
        ));
        measurements.push_str("live_stats_calls=500\n");
        measurements.push_str(&format!(
            "live_stats_total_us={}\n",
            stats_elapsed.as_micros()
        ));
        measurements.push_str(&format!(
            "live_stats_mean_ns={}\n",
            stats_elapsed.as_nanos() / 500
        ));
        measurements.push_str(&format!("frame_map_cells={}\n", grid.cols * grid.rows));
        measurements.push_str(&format!("frame_map_bytes={map_bytes}\n"));
        measurements.push_str(&format!("frame_col_times_bytes={col_times_bytes}\n"));
        measurements.push_str(&format!(
            "frame_col_times_max_bytes={}\n",
            2048 * std::mem::size_of::<u64>()
        ));
        measurements.push_str(&format!("frame_map_max_bytes={}\n", MAX_CELLS * 4));
        measurements.push_str(&format!("window_dib_bytes={dib_bytes}\n"));
        measurements.push_str(&format!("ss_scratch_bytes={scratch_bytes}\n"));
        measurements.push_str("ss_scratch_cap_bytes=524288\n");
        measurements.push_str(&format!("deterministic_panels_checked={deterministic_checks}\n"));
        measurements.push_str("deterministic_mismatches=0\n");

        fs::write(out.join("manifest.txt"), manifest).unwrap();
        fs::write(out.join("measurements.txt"), &measurements).unwrap();
        println!("{measurements}");
    }
}
