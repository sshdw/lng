//! One premultiplied BGRA surface. All lens distances are in 96-DPI units.
use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
};
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

const CONFIG: PCWSTR = w!("Software\\LngPill");
const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
pub const PALETTE: PCWSTR = w!("Palette");
pub const AUTO: PCWSTR = w!("AutoCorrect");
pub const FLAT: PCWSTR = w!("DisableRefraction");
fn read(key: PCWSTR, name: PCWSTR, fallback: u32) -> u32 {
    let mut v = 0u32;
    let mut size = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_ok() && size == 4 {
        v
    } else {
        fallback
    }
}
pub fn preference(name: PCWSTR) -> u32 {
    read(CONFIG, name, 0)
}
pub fn save(name: PCWSTR, v: u32) -> bool {
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            CONFIG,
            name,
            REG_DWORD.0,
            Some((&v as *const u32).cast()),
            4,
        )
        .is_ok()
    }
}

type Color = [f32; 3];
const WHITE: Color = [255.; 3];
const BLACK: Color = [0.; 3];
fn rgb(c: u32) -> Color {
    [
        (c >> 16 & 255) as f32,
        (c >> 8 & 255) as f32,
        (c & 255) as f32,
    ]
}
fn mix(a: Color, b: Color, t: f32) -> Color {
    [
        a[0] + t * (b[0] - a[0]),
        a[1] + t * (b[1] - a[1]),
        a[2] + t * (b[2] - a[2]),
    ]
}
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    shell: Color,
    idle: Color,
    ink: Color,
    top: Color,
    bottom: Color,
    pub dark: bool,
    pub solid: bool,
    pub refract: bool,
    contrast: bool,
}
impl Palette {
    pub fn preset(dark: bool, index: u32) -> Self {
        let pair = match (index, dark) {
            (1, true) => (0x80e9cd, 0x46cfab),
            (1, false) => (0x067962, 0x006451),
            (2, true) => (0xc4bbff, 0xa497ff),
            (2, false) => (0x714fca, 0x5835b2),
            (_, true) => (0x94d6ff, 0x62adff),
            (_, false) => (0x2864d5, 0x1a4eb8),
        };
        Self {
            dark,
            solid: false,
            refract: true,
            contrast: false,
            shell: rgb(if dark { 0x2d3341 } else { 0xf2f7ff }),
            idle: rgb(if dark { 0xf2f6ff } else { 0x435065 }),
            ink: if dark { BLACK } else { WHITE },
            top: rgb(pair.0),
            bottom: rgb(pair.1),
        }
    }
    pub fn system(accent: (u8, u8, u8)) -> Self {
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        if unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some((&mut hc as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
        {
            let sys = |id| rgb(unsafe { GetSysColor(id) }.swap_bytes() >> 8);
            return Self {
                shell: sys(COLOR_WINDOW),
                idle: sys(COLOR_WINDOWTEXT),
                ink: sys(COLOR_HIGHLIGHTTEXT),
                top: sys(COLOR_HIGHLIGHT),
                bottom: sys(COLOR_HIGHLIGHT),
                solid: true,
                refract: false,
                dark: false,
                contrast: true,
            };
        }
        let idx = preference(PALETTE);
        let mut p = Self::preset(read(PERSONALIZE, w!("AppsUseLightTheme"), 1) == 0, idx);
        p.solid = read(PERSONALIZE, w!("EnableTransparency"), 1) == 0;
        p.refract = !p.solid && preference(FLAT) == 0;
        // The optional Windows variant uses the accent hue with normalized lightness.
        if idx == 3 {
            let c = [accent.0 as f32, accent.1 as f32, accent.2 as f32];
            let min = c[0].min(c[1]).min(c[2]);
            let spread = c[0].max(c[1]).max(c[2]) - min;
            if spread >= 24. {
                let hue = c.map(|v| 255. * (v - min) / spread);
                if p.dark {
                    p.top = mix(hue, WHITE, 0.72);
                    p.bottom = mix(hue, WHITE, 0.55)
                } else {
                    p.top = mix(hue, BLACK, 0.54);
                    p.bottom = mix(hue, BLACK, 0.65)
                }
            }
        }
        let [r, g, b] = p.top;
        p.ink = if crate::accent::capsule_text_is_black(crate::accent::Rgb {
            r: r as u8,
            g: g as u8,
            b: b as u8,
        }) {
            BLACK
        } else {
            WHITE
        };
        p
    }
    pub fn accent(self) -> (u8, u8, u8) {
        let [r, g, b] = mix(self.top, self.bottom, 0.5);
        (r as u8, g as u8, b as u8)
    }
}
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Motion {
    pub velocity: f32,
    pub press: f32,
    pub contact: f32,
    pub hover: f32,
    pub pointer: f32,
}
pub struct Lens {
    pub w: usize,
    pub h: usize,
    pub pad: usize,
    pub height: usize,
    pub center: f32,
    pub width: f32,
    pub cap_h: f32,
    pub motion: Motion,
    pub palette: Palette,
}
// A narrow, smooth highlight, evaluated only near the rim.
fn bell(x: f32) -> f32 {
    if x.abs() >= 3.0 {
        0.
    } else {
        (-x * x).exp()
    }
}
fn unit(v: f32) -> f32 {
    v.clamp(0., 1.)
}

/// Source-over for unpremultiplied colors with separate alpha. `c`/`a` is the
/// destination (below), `top`/`ta` the source painted above it.
/// Returns the resulting unpremultiplied color and alpha.
#[inline]
fn over(c: Color, a: f32, top: Color, ta: f32) -> (Color, f32) {
    let a = unit(a);
    let ta = unit(ta);
    let oa = ta + a * (1. - ta);
    if oa <= 1e-6 {
        return (c, 0.);
    }
    (mix(c, top, ta / oa), oa)
}

/// Frame activity normalized so that ~12% mean luma delta is "busy".
fn busy_level(busy: f32) -> f32 {
    (busy / 0.12).clamp(0., 1.)
}

/// Shell opacity at a bevel distance. Busy backdrops get a slightly denser
/// tint so text and highlights stay legible over detailed content.
fn material_tint(edge: f32, dark: bool, busy: f32) -> f32 {
    let adaptive = if dark { 0.10 } else { 0.14 } * unit(busy);
    (0.27 + 0.55 * unit(edge / 6.) + adaptive).min(0.92)
}

/// Baked background transmission factor (before coverage and `1 - tint`).
fn transmission_scale(busy: f32, retention: f32) -> f32 {
    0.86 * (1. - 0.35 * unit(busy)) * unit(retention)
}

/// Shadow opacity before the spatial falloff; darker over busy content.
fn shadow_base(dark: bool, busy: f32) -> f32 {
    let base = if dark { 0.23 } else { 0.125 };
    base * (0.85 + 0.50 * unit(busy))
}

/// Calmer rim over bright backgrounds, full energy over dark and neutral ones.
fn rim_rolloff(mean_luma: f32) -> f32 {
    1. - 0.45 * unit((mean_luma - 0.5) * 2.)
}

impl Lens {
    pub fn draw(
        &self,
        pixels: &mut [u8],
        glyphs: &[u8],
        backdrop: Option<&crate::backdrop::Frame>,
    ) {
        debug_assert_eq!(pixels.len(), self.w * self.h * 4);
        let p = self.palette;
        let scale = self.height as f32 / 32.;
        let inv = 1. / scale;
        let axis = (self.w - 2 * self.pad) as f32 * 0.5 * inv - 16.;
        let axis = axis.max(0.);
        let center = (self.center - self.w as f32 * 0.5) * inv;
        let radius = self.cap_h * 0.5 * inv - self.motion.press * 0.48;
        let track = (self.width * 0.5 * inv - radius).max(0.);
        let velocity = self.motion.velocity;
        let bw = self.w - 2 * self.pad;
        // Floor highlight widths to at least a fraction of a physical pixel so
        // hairlines do not vanish at 100% scaling and stay crisp at 250%.
        let px = inv;
        let sig = |base: f32, floor_px: f32| base.max(floor_px * px);
        let sigma_rim = sig(0.34, 0.75);
        let sigma_inner = sig(0.55, 0.80);
        let sigma_lobe = sig(1.1, 0.90);
        let sigma_capsule = sig(0.42, 0.75);
        let sigma_capsule_lobe = sig(1.1, 0.90);
        let energy = 1. + 0.35 * velocity.abs().min(1.);
        let backdrop = backdrop.filter(|_| !p.solid && p.refract);
        // Per-sample retention fades both transmission and adaptive terms to
        // the neutral live fallback (retention 0 is byte-identical to None).
        let stats = backdrop
            .map(|frame| frame.stats())
            .unwrap_or(crate::backdrop::FrameStats::NEUTRAL);
        let base_luma = stats.mean_luma;
        let base_busy = busy_level(stats.busy);
        let frame_retention = backdrop.map(|f| unit(f.retention())).unwrap_or(0.);
        let uv = [scale / self.w as f32, scale / self.h as f32];
        for (row, line) in pixels.chunks_exact_mut(4 * self.w).enumerate() {
            let y = (row as f32 + 0.5 - self.pad as f32) * inv - 16.;
            let glint = unit(-y / 15.);
            let gradient = mix(p.top, p.bottom, unit((y + radius) / (2. * radius)));
            for (col, px) in line.chunks_exact_mut(4).enumerate() {
                let x = (col as f32 + 0.5 - self.w as f32 * 0.5) * inv;
                let ox = x - x.clamp(-axis, axis);
                let d = (ox * ox + y * y).sqrt();
                let edge = 16. - d;
                let shadow_dist = (ox * ox + (y - 2.) * (y - 2.)).sqrt() - 16.;
                let shadow_for = |busy: f32| {
                    if p.contrast || row + 1 == self.h {
                        0.
                    } else {
                        shadow_base(p.dark, busy) * bell(shadow_dist.max(0.) / 5.65)
                    }
                };
                let coverage = unit(edge * scale + 0.5);
                if coverage <= 0. {
                    let shadow = shadow_for(base_busy * frame_retention);
                    let alpha_byte = (shadow * 255. + 0.5).clamp(0., 255.) as u8;
                    px.copy_from_slice(&[0, 0, 0, alpha_byte]);
                    continue;
                }
                let rel = x - center;
                let dx = rel - rel.clamp(-track, track);
                let inner = (dx * dx + y * y).sqrt();
                let sd = radius - inner;
                let on = unit(sd * scale + 0.5);
                let (mut color, mut alpha, busy_px) = if p.solid {
                    (p.shell, 1., 0.)
                } else {
                    // Rounded bevel displaces the desktop along the surface
                    // normal. A shallow counter-bend creates an inner caustic.
                    let bend = 7.2 * unit(1. - edge / 6.).powi(2) - 1.15 * bell((edge - 4.) / 2.);
                    let normal = (ox * 0.62 + y * 0.78) / d.max(0.001);
                    let lobe = normal.abs().powi(5);
                    let lens_y = y - bend * y / d.max(0.001);
                    let mut sample = None;
                    if let Some(frame) = backdrop {
                        let slope = bend / d.max(0.001);
                        // Second refracting surface follows the moving selection.
                        let power = on * (4.0 + self.motion.press) * unit(1. - sd / 5.).powi(2)
                            / inner.max(0.001);
                        let sx = x * 0.974 - slope * ox - power * dx;
                        let sy = y * 0.95 - (slope + power) * y;
                        sample = frame.sample_retained(0.5 + uv[0] * sx, 0.5 + uv[1] * sy);
                    }
                    // Per-column TTL/retention: expired columns return None and
                    // fall back to neutral live material; fading columns scale
                    // transmission and adaptive tint/shadow/rim continuously.
                    let (light, sample_coverage, retention) = match sample {
                        Some((light, coverage, retention)) => {
                            (light, coverage, unit(retention))
                        }
                        None => ([0.; 3], 0., 0.),
                    };
                    let mean_luma = 0.5 + (base_luma - 0.5) * retention;
                    let busy_px = base_busy * retention;
                    let tint = material_tint(edge, p.dark, busy_px);
                    let mut alpha = tint;
                    let mut c = p.shell;
                    if retention > 0. && sample_coverage > 0. {
                        // Baked light replaces the live background share: the
                        // premultiplied material stays shell*tint + light*transmitted
                        // with alpha = tint + transmitted. When the sample matches the
                        // desktop this composites identically to the live fallback
                        // (alpha = tint) and fades continuously with retention.
                        let transmitted = (1. - tint)
                            * transmission_scale(busy_px, retention)
                            * sample_coverage;
                        if transmitted > 0. {
                            alpha += transmitted;
                            c = mix(p.shell, light, transmitted / alpha);
                        }
                    }
                    c = mix(c, WHITE, 0.095 * unit(-lens_y / 15.));
                    c = mix(
                        c,
                        BLACK,
                        (if p.dark { 0.26 } else { 0.18 }) * bell((edge - 1.1) / sigma_inner),
                    );
                    let hot = if self.motion.hover > 0. && edge < 5. {
                        self.motion.hover
                            * bell((x - self.motion.pointer) / 14.)
                            * bell((edge - 1.5) / 1.7)
                            * 0.28
                    } else {
                        0.
                    };
                    // The outer rim keeps the capsule silhouette solid at
                    // neutral luminance; roll-off only calms bright backdrops.
                    let rim = unit(
                        (hot
                            + (0.58 + 0.62 * lobe) * bell((edge - 0.38) / sigma_rim)
                            + 0.30 * lobe * bell((edge - 2.1) / sigma_lobe)
                            + 0.09 * bell((edge - 4.6) / 2.8))
                            * energy,
                    ) * rim_rolloff(mean_luma);
                    (c, alpha) = over(c, alpha, WHITE, rim);
                    // The glint now adds premultiplied white instead of alpha alone.
                    (c, alpha) = over(c, alpha, WHITE, 0.15 * glint);
                    (c, alpha, busy_px)
                };
                let shadow = shadow_for(busy_px);
                if on > 0. {
                    let mut c = gradient;
                    if !p.solid {
                        let shine = unit(-rel * 0.035 - y * 0.055 + 0.2 + velocity * 0.60);
                        let rr = radius.max(1.);
                        let band_y = y + 0.62 * rr + 0.16 * rr * (rel / rr) * (rel / rr);
                        let top_band = (-(band_y / (0.30 * rr)).powi(2)).exp();
                        let spec_gain = 1. + 0.20 * self.motion.press;
                        let spec = 0.1
                            * self.motion.hover
                            * bell((x - self.motion.pointer) / 11.)
                            * unit((-y - 5.) / 7.)
                            + (0.19 + 0.66 * shine) * bell((sd - 0.40) / sigma_capsule)
                            + 0.17 * shine * bell((sd - 1.7) / sigma_capsule_lobe)
                            + 0.12
                                * self.motion.press
                                * bell((rel - self.motion.contact) / 8.)
                                * unit((-y - 4.) / 8.)
                            + 0.09
                                * top_band
                                * unit((sd - 4.5) / 2.0)
                                * (0.6 + 0.4 * shine)
                                * spec_gain;
                        c = mix(color, c, 0.96 - 0.34 * unit(1. - sd / 3.5));
                        c = mix(c, WHITE, unit(spec));
                    }
                    (color, alpha) = over(color, alpha, c, on);
                }
                if col >= self.pad
                    && col < self.pad + bw
                    && row >= self.pad
                    && row < self.pad + self.height
                {
                    let idx = (row - self.pad) * bw + col - self.pad;
                    let text = glyphs[idx] as f32 / 255.;
                    if text > 0. {
                        let ink = mix(p.idle, p.ink, on);
                        (color, alpha) = over(color, alpha, ink, text);
                    }
                }
                alpha *= coverage;
                let alpha_byte = ((alpha + (1. - alpha) * shadow) * 255. + 0.5).clamp(0., 255.) as u8;
                let mul = |v: f32| {
                    ((v * alpha + 0.5).clamp(0., 255.) as u8).min(alpha_byte)
                };
                px.copy_from_slice(&[
                    mul(color[2]),
                    mul(color[1]),
                    mul(color[0]),
                    alpha_byte,
                ]);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::{synthetic_frame, Frame};

    fn luminance(c: Color) -> f64 {
        crate::accent::relative_luminance(crate::accent::Rgb {
            r: c[0] as u8,
            g: c[1] as u8,
            b: c[2] as u8,
        })
    }
    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn theme_contrast() {
        for dark in [false, true] {
            for i in 0..3 {
                let p = Palette::preset(dark, i);
                for c in [p.top, p.bottom] {
                    assert!(contrast(c, p.ink) >= 4.5);
                }
                for back in [BLACK, WHITE] {
                    assert!(contrast(mix(back, p.shell, 0.82), p.idle) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn over_matches_premultiplied_source_over_and_is_bounded() {
        let bases = [[0., 0., 0.], [10., 120., 250.], [255., 255., 255.]];
        let tops = [[255., 40., 0.], [0., 200., 80.], [255., 255., 255.]];
        for base in bases {
            for top in tops {
                for a in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                    for ta in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                        let (c, oa) = over(base, a, top, ta);
                        let expected_a = ta + a * (1. - ta);
                        assert!((oa - expected_a).abs() < 1e-6);
                        assert!((0.0..=1.0).contains(&oa));
                        if oa > 1e-6 {
                            for k in 0..3 {
                                let premult = top[k] * ta + base[k] * a * (1. - ta);
                                let expected = premult / oa;
                                assert!(
                                    (c[k] - expected).abs() < 1e-3,
                                    "channel {k}: {} vs {expected}",
                                    c[k]
                                );
                                assert!(c[k] >= -1e-4 && c[k] <= 255. + 1e-3);
                            }
                        }
                    }
                }
                // Opaque top and transparent top edge cases.
                assert_eq!(over(base, 0.4, top, 1.0), (top, 1.0));
                assert_eq!(over(base, 0.4, top, 0.0), (base, 0.4));
                // Grouping must agree with a premultiplied compositor.
                let top2 = [30., 240., 90.];
                for (a1, a2) in [(0.3f32, 0.6f32), (0.7, 0.2)] {
                    let (c1, oa1) = over(base, 0.5, top, a1);
                    let (left, la) = over(c1, oa1, top2, a2);
                    let (ct, ta) = over(top, a1, top2, a2);
                    let (right, ra) = over(base, 0.5, ct, ta);
                    assert!((la - ra).abs() < 1e-5);
                    for k in 0..3 {
                        assert!((left[k] - right[k]).abs() < 1e-3);
                    }
                }
            }
        }
    }

    #[test]
    fn adaptive_terms_are_bounded_and_monotone() {
        assert_eq!(busy_level(-1.), 0.);
        assert_eq!(busy_level(0.), 0.);
        assert_eq!(busy_level(0.12), 1.);
        assert_eq!(busy_level(1.), 1.);
        for dark in [false, true] {
            for edge in [0.0f32, 1., 3., 6., 9.] {
                let neutral = material_tint(edge, dark, 0.);
                let old = 0.27 + 0.55 * unit(edge / 6.);
                assert!((neutral - old.min(0.92)).abs() < 1e-6);
                let busy = material_tint(edge, dark, 1.);
                assert!(busy >= neutral && busy <= 0.92);
                assert!(material_tint(edge, dark, 0.5) <= busy + 1e-6);
            }
            let low = shadow_base(dark, 0.);
            let high = shadow_base(dark, 1.);
            assert!(low > 0.0 && high > low);
            assert!((low / high - 0.85 / 1.35).abs() < 1e-5);
        }
        assert!((transmission_scale(0., 1.) - 0.86).abs() < 1e-6);
        assert!(transmission_scale(1., 1.) < transmission_scale(0., 1.));
        assert_eq!(transmission_scale(0., 0.), 0.);
        assert!((rim_rolloff(0.) - 1.0).abs() < 1e-6);
        assert!((rim_rolloff(0.5) - 1.0).abs() < 1e-6);
        assert!((rim_rolloff(0.75) - 0.775).abs() < 1e-6);
        assert!((rim_rolloff(1.) - 0.55).abs() < 1e-6);
        let mut previous = 1.0f32;
        for luma in [0.0f32, 0.25, 0.5, 0.6, 0.75, 0.9, 1.0] {
            let r = rim_rolloff(luma);
            assert!((0.55..=1.0).contains(&r));
            assert!(r <= previous + 1e-6);
            previous = r;
        }
    }

    #[test]
    fn outer_capsule_endpoints_stay_painted_after_rim_changes() {
        // Mirrors the 96-DPI Presenter replay geometry: 2 labels of 20 px,
        // 2x2 supersampling, active capsule on the first segment.
        let (w, h, factor) = (124usize, 64usize, 2usize);
        let lens = Lens {
            w: w * factor,
            h: h * factor,
            pad: 16 * factor,
            height: 32 * factor,
            center: 39.0 * factor as f32,
            width: 40.0 * factor as f32,
            cap_h: 26.0 * factor as f32,
            motion: Motion::default(),
            palette: Palette::preset(false, 0),
        };
        let glyphs = vec![0u8; (lens.w - 2 * lens.pad) * lens.height];
        let mut src = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut src, &glyphs, None);
        let alpha = |x: usize, y: usize| {
            let mut sum = 0u16;
            for dy in 0..factor {
                for dx in 0..factor {
                    let sx = x * factor + dx;
                    let sy = y * factor + dy;
                    sum += src[(sy * lens.w + sx) * 4 + 3] as u16;
                }
            }
            ((sum + 2) / 4) as u8
        };
        let edge_y = 29usize;
        assert!(alpha(16, edge_y) >= 128, "left endpoint alpha {}", alpha(16, edge_y));
        assert!(alpha(107, edge_y) >= 128, "right endpoint alpha {}", alpha(107, edge_y));
        assert!(alpha(16, 16) < 128, "rounded corner must stay unpainted");
        assert!(alpha(107, 16) < 128, "rounded corner must stay unpainted");
    }

    fn test_lens(height: usize, dark: bool, index: u32, motion: Motion) -> (Lens, usize, usize) {
        let body_w = height * 4;
        let pad = height / 2;
        let w = body_w + 2 * pad;
        let h = height + 2 * pad;
        let scale = height as f32 / 32.;
        let lens = Lens {
            w,
            h,
            pad,
            height,
            center: w as f32 * 0.5,
            width: (body_w as f32 * 0.62).max(24. * scale),
            cap_h: 26. * scale,
            motion,
            palette: Palette::preset(dark, index),
        };
        (lens, body_w, height)
    }

    fn render_sample(lens: &Lens, glyphs: &[u8], backdrop: Option<&Frame>) -> Vec<u8> {
        let mut pixels = vec![0u8; lens.w * lens.h * 4];
        lens.draw(&mut pixels, glyphs, backdrop);
        pixels
    }

    #[test]
    fn lens_is_deterministic_alpha_bounded_and_retention_continuous() {
        let motions = [
            Motion::default(),
            Motion {
                velocity: 1.0,
                press: 1.0,
                contact: 0.0,
                hover: 1.0,
                pointer: 0.0,
            },
        ];
        for height in [32usize, 40, 48, 56, 64, 80] {
            for dark in [true, false] {
                let mut frame = synthetic_frame(
                    (height + height) as i32,
                    height as i32,
                    dark,
                );
                let mut glyphs = Vec::new();
                let mut cached = None;
                for index in 0..3 {
                    for motion in motions {
                        let (lens, body_w, body_h) =
                            test_lens(height, dark, index, motion);
                        if cached.as_ref().map(|(w, h, _)| (*w, *h)) != Some((lens.w, lens.h)) {
                            let len = body_w * body_h;
                            glyphs = (0..len).map(|i| ((i * 37) % 256) as u8).collect();
                            cached = Some((lens.w, lens.h, len));
                        }
                        let live = render_sample(&lens, &glyphs, None);
                        for (retention, expect_same_as_live) in
                            [(1.0f32, false), (0.5, false), (0.0, true)]
                        {
                            frame.set_retention(retention);
                            let pixels = render_sample(&lens, &glyphs, Some(&frame));
                            assert!(
                                pixels
                                    .chunks_exact(4)
                                    .all(|px| px[..3].iter().all(|c| *c <= px[3])),
                                "premultiplied channel exceeds alpha at height {height}, dark {dark}, palette {index}"
                            );
                            if expect_same_as_live {
                                assert_eq!(
                                    pixels, live,
                                    "retention 0 must equal the live fallback"
                                );
                            } else {
                                assert_ne!(pixels, live);
                            }
                            let again = render_sample(&lens, &glyphs, Some(&frame));
                            assert_eq!(pixels, again, "composition must be deterministic");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn live_fallback_never_exceeds_alpha_bounds_without_backdrop() {
        for dark in [true, false] {
            for index in 0..3 {
                let (lens, _bw, _bh) = test_lens(48, dark, index, Motion::default());
                let glyphs = vec![128u8; (lens.w - 2 * lens.pad) * lens.height];
                let pixels = render_sample(&lens, &glyphs, None);
                assert!(pixels
                    .chunks_exact(4)
                    .all(|px| px[..3].iter().all(|c| *c <= px[3])));
                assert_eq!(pixels[3], 0);
            }
        }
    }
}
