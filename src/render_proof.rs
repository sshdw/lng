//! Synthetic test harness for the actual Win32 renderer. No desktop capture.
use super::*;

#[test]
fn small_pill_matches_reference_more_closely_with_supersampling() {
    // Compare at display size against a much denser offline reference.
    // Exclude glyphs here: their hinting intentionally depends on physical DPI.
    for (w, h) in [(157usize, 64usize), (201, 80), (236, 96)] {
        let scale = h as f32 / 64.;
        let raster = |factor: usize| {
            let k = factor as f32 * scale;
            let mut pixels = vec![0u8; w * h * factor * factor * 4];
            Lens {
                w: w * factor,
                h: h * factor,
                pad: h * factor / 4,
                height: h * factor / 2,
                center: 37.35 * k,
                width: 36. * k,
                cap_h: 26. * k,
                motion: Motion::default(),
                palette: Palette::preset(true, 2),
            }
            .draw(&mut pixels, &vec![0; w * h * factor * factor], None);
            let mut size = factor;
            while size > 1 {
                size /= 2;
                let mut reduced = vec![0u8; w * h * size * size * 4];
                resolve_2x(&pixels, &mut reduced, w * size);
                pixels = reduced;
            }
            pixels
        };
        let reference = raster(8);
        let error = |factor| {
            raster(factor)
                .iter()
                .zip(&reference)
                .map(|(&a, &b)| u64::from(a.abs_diff(b)).pow(2))
                .sum::<u64>()
        };
        let initial = error(1);
        let resolved = error(sample_factor(w as i32, h as i32, h as i32 / 2));
        println!(
            "{} dpi, glass squared error versus 8x grid: {initial} -> {resolved}",
            h * 3 / 2
        );
        assert!(resolved < initial / 2);
    }
}

// Match Backdrop::synthetic so the native refraction is evaluated against
// the very same stripe that appears below the translucent window.
fn over_stripe(pixels: &mut [u8], w: i32, h: i32, dark: bool) {
    for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
        let u = ((i % w as usize) as f32 + 0.5) / w as f32;
        let v = ((i / w as usize) as f32 + 0.5) / h as f32;
        let [r, g, b] = crate::backdrop::synthetic_rgb(u, v, dark);
        for (k, channel) in [b, g, r].into_iter().enumerate() {
            px[k] += ((u16::from(255 - px[3]) * channel as u16 + 127) / 255) as u8;
        }
        px[3] = 255;
    }
}

#[test]
fn expired_backdrop_falls_back_to_clean_live_material() {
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
    p.palette = Palette::preset(true, 0);
    p.labels = ["EN", "RU", "KZ"]
        .into_iter()
        .enumerate()
        .map(|(i, text)| PillLabel {
            text: text.into(),
            request_hkl: Some(i as isize + 1),
        })
        .collect();
    for dpi in [96, 144, 240] {
        p.metrics = frame_metrics(dpi);
        assert!(p.ensure_format(p.metrics.font_px));
        p.layout = layout_body(&p.measure_labels().unwrap(), &p.metrics);
        let pad = p.metrics.shadow_pad;
        let (w, h) = (p.layout.body_w + pad * 2, p.layout.body_h + pad * 2);
        let (x, width) = capsule_target(&p.layout, 0, pad);
        let live = p.render_pixels(w, h, x as f32, width as f32).unwrap();
        let live_again = p.render_pixels(w, h, x as f32, width as f32).unwrap();
        assert_eq!(live, live_again, "composition must be deterministic at {dpi} dpi");
        assert!(live.chunks_exact(4).all(|px| px[..3].iter().all(|c| *c <= px[3])));

        p.backdrop.synthetic(w, h, true);
        let fresh = p.render_pixels(w, h, x as f32, width as f32).unwrap();
        assert_ne!(fresh, live);
        assert!(fresh.chunks_exact(4).all(|px| px[..3].iter().all(|c| *c <= px[3])));

        // Synthetic frames start at t=0; advancing to the TTL must drop them
        // and reproduce the exact live fallback with no baked colors left.
        assert!(p.backdrop.expire(crate::backdrop::FRAME_TTL_MS));
        assert!(p.backdrop.frame().is_none());
        p.last_frame = None;
        let fallback = p.render_pixels(w, h, x as f32, width as f32).unwrap();
        assert_eq!(fallback, live);
    }
}

#[test]
fn native_material_matrix() {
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
    p.labels = ["EN", "RU", "KZ"]
        .into_iter()
        .enumerate()
        .map(|(i, text)| PillLabel {
            text: text.into(),
            request_hkl: Some(i as isize + 1),
        })
        .collect();
    for dpi in [96, 120, 144, 192, 288] {
        p.metrics = frame_metrics(dpi);
        assert!(p.ensure_format(p.metrics.font_px));
        p.layout = layout_body(&p.measure_labels().unwrap(), &p.metrics);
        let pad = p.metrics.shadow_pad;
        let (w, h) = (p.layout.body_w + pad * 2, p.layout.body_h + pad * 2);
        for dark in [true, false] {
            for i in 0..3 {
                p.palette = Palette::preset(dark, i);
                for active in 0..3 {
                    let (x, width) = capsule_target(&p.layout, active, pad);
                    let pixels = p.render_pixels(w, h, x as f32, width as f32).unwrap();
                    assert!(pixels
                        .chunks_exact(4)
                        .all(|px| px[..3].iter().all(|c| *c <= px[3])));
                    assert_eq!(pixels[3], 0);
                    let a = (h / 2 * w + (x + width / 2.) as i32) as usize * 4;
                    assert_eq!(pixels[a + 3], 255);
                    if let Ok(dir) = std::env::var("LNG_PROOF") {
                        if i == 0 || dpi == 192 || dpi == 120 {
                            std::fs::write(
                                format!("{dir}/{dpi}-{dark}-{i}-{active}-{w}-{h}.bgra"),
                                &pixels,
                            )
                            .unwrap();
                        }
                    }
                    if active == i as usize {
                        p.backdrop.synthetic(w, h, dark);
                        let mut glass = p.render_pixels(w, h, x as f32, width as f32).unwrap();
                        assert_ne!(glass, pixels);
                        assert!(glass
                            .chunks_exact(4)
                            .all(|px| px[..3].iter().all(|c| *c <= px[3])));
                        if let Ok(dir) = std::env::var("LNG_PROOF") {
                            over_stripe(&mut glass, w, h, dark);
                            std::fs::write(
                                format!("{dir}/glass-{dpi}-{dark}-{i}-{active}-{w}-{h}.bgra"),
                                &glass,
                            )
                            .unwrap();
                        }
                        p.backdrop.clear();
                    }
                }
            }
        }
    }
    if std::env::var_os("LNG_PROOF").is_some() {
        let dir = std::env::var("LNG_PROOF").unwrap();
        let m = frame_metrics(192);
        p.metrics = m;
        p.ensure_format(m.font_px);
        p.layout = layout_body(&p.measure_labels().unwrap(), &m);
        let w = p.layout.body_w + 2 * m.shadow_pad;
        let h = p.layout.body_h + 2 * m.shadow_pad;
        p.palette = Palette::preset(true, 0);
        let pos = |i| {
            let (x, width) = capsule_target(&p.layout, i, m.shadow_pad);
            CapsulePose::from_edges(x, width)
        };
        let (left, mid, right) = (pos(0), pos(1), pos(2));
        let grab = CapsulePose {
            center: mid.center + 0.38 * (right.center - mid.center),
            width: mid.width,
        };
        let arc = CapsuleSpring::settle(grab, mid, -0.62, 1050, 14., true);
        let click = CapsuleSpring::settle(mid, right, 0., 1700, 14., true);
        let reset = CapsuleSpring::settle(right, left, 0., 2380, 14., true);
        let mut buffer = Vec::new();
        let mut glass_buffer = Vec::new();
        for frame in 0..90 {
            let now = frame * 30;
            let t = ((now as f64 - 300.) / 750.).clamp(0., 1.);
            let (mut cap, speed) = if now < 1050 {
                let phase = std::f64::consts::PI * t * 1.39;
                let offset = 0.5 - 0.5 * phase.cos();
                let mut pose = CapsulePose {
                    center: left.center + (right.center - left.center) * offset,
                    width: mid.width,
                };
                let speed =
                    (right.center - left.center) * 0.5 * phase.sin() * 1.39 * std::f64::consts::PI
                        / 750.;
                pose.width += 7.2 * (speed.abs() / 0.64).min(1.);
                (pose, speed)
            } else if now < 1700 {
                arc.sample(now)
            } else if now < 2380 {
                click.sample(now)
            } else {
                reset.sample(now)
            };
            cap = Track {
                left: (m.shadow_pad + 1) as f64,
                right: (w - m.shadow_pad - 1) as f64,
            }
            .clamp(cap);
            let motion = Motion {
                velocity: (speed / 2.) as f32,
                press: if (240..1050).contains(&now) { 1. } else { 0. },
                contact: -3.,
                ..Motion::default()
            };
            p.compose(w, h, cap, motion, 0, 1.).unwrap();
            let pixels = unsafe {
                std::slice::from_raw_parts(
                    p.dib.as_ref().unwrap().bits,
                    w as usize * h as usize * 4,
                )
            };
            buffer.extend_from_slice(pixels);
            p.backdrop.synthetic(w, h, true);
            p.compose(w, h, cap, motion, 0, 1.).unwrap();
            let pixels = unsafe {
                std::slice::from_raw_parts(
                    p.dib.as_ref().unwrap().bits,
                    w as usize * h as usize * 4,
                )
            };
            let start = glass_buffer.len();
            glass_buffer.extend_from_slice(pixels);
            over_stripe(&mut glass_buffer[start..], w, h, true);
            p.backdrop.clear();
        }
        std::fs::write(format!("{dir}/motion-{w}-{h}.bgra"), buffer).unwrap();
        std::fs::write(format!("{dir}/glass-motion-{w}-{h}.bgra"), glass_buffer).unwrap();
        let m = frame_metrics(120);
        p.metrics = m;
        p.ensure_format(m.font_px);
        p.layout = layout_body(&p.measure_labels().unwrap(), &m);
        let w = p.layout.body_w + 2 * m.shadow_pad;
        let h = p.layout.body_h + 2 * m.shadow_pad;
        let (x, width) = capsule_target(&p.layout, 0, m.shadow_pad);
        p.backdrop.synthetic(w, h, true);
        let mut t = Vec::new();
        for i in 0..1000 {
            let start = std::time::Instant::now();
            p.compose(
                w,
                h,
                CapsulePose::from_edges(x + (i % 100) as f64, width),
                Motion::default(),
                0,
                1.,
            )
            .unwrap();
            t.push(start.elapsed().as_micros());
        }
        t.sort();
        println!(
            "120 dpi composition only, synthetic backdrop, 1000 frames, median={} us, p95={} us",
            t[500], t[950]
        );
    }
}
