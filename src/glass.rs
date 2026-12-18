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
        let edge_aa = (scale * 0.75).min(1.);
        let backdrop = backdrop.filter(|_| !p.solid && p.refract);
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
                let shadow = if p.contrast || row + 1 == self.h {
                    0.
                } else {
                    (if p.dark { 0.23 } else { 0.125 }) * bell(shadow_dist.max(0.) / 5.65)
                };
                let coverage = unit(edge * scale + 0.5);
                if coverage <= 0. {
                    px.copy_from_slice(&[0, 0, 0, (shadow * 255. + 0.5) as u8]);
                    continue;
                }
                let rel = x - center;
                let dx = rel - rel.clamp(-track, track);
                let inner = (dx * dx + y * y).sqrt();
                let sd = radius - inner;
                let on = unit(sd * scale + 0.5);
                let (mut color, mut alpha) = if p.solid {
                    (p.shell, 1.)
                } else {
                    // Rounded bevel displaces the desktop along the surface
                    // normal. A shallow counter-bend creates an inner caustic.
                    let bend = 7.2 * unit(1. - edge / 6.).powi(2) - 1.15 * bell((edge - 4.) / 2.);
                    let normal = (ox * 0.62 + y * 0.78) / d.max(0.001);
                    let lobe = normal.abs().powi(5);
                    let lens_y = y - bend * y / d.max(0.001);
                    let tint = 0.27 + 0.55 * unit(edge / 6.);
                    let mut alpha = tint;
                    let mut c = p.shell;
                    if let Some(frame) = backdrop {
                        let slope = bend / d.max(0.001);
                        // Second refracting surface follows the moving selection.
                        let power = on * (4.0 + self.motion.press) * unit(1. - sd / 5.).powi(2)
                            / inner.max(0.001);
                        let sx = x * 0.974 - slope * ox - power * dx;
                        let sy = y * 0.95 - (slope + power) * y;
                        if let Some((light, coverage)) =
                            frame.sample(0.5 + uv[0] * sx, 0.5 + uv[1] * sy)
                        {
                            // Keep part of the transmission live through DWM.
                            // A window moving behind us cannot freeze the whole lens.
                            let transmitted = (1. - tint) * 0.86 * coverage;
                            alpha += transmitted;
                            c = mix(p.shell, light, transmitted / alpha);
                        }
                    }
                    c = mix(c, WHITE, 0.095 * unit(-lens_y / 15.));
                    c = mix(
                        c,
                        BLACK,
                        (if p.dark { 0.26 } else { 0.18 }) * bell((edge - 1.1) / 0.55),
                    );
                    let hot = if self.motion.hover > 0. && edge < 5. {
                        self.motion.hover
                            * bell((x - self.motion.pointer) / 14.)
                            * bell((edge - 1.5) / 1.7)
                            * 0.28
                    } else {
                        0.
                    };
                    let rim = hot
                        + (0.47 + 0.50 * lobe) * bell((edge - 0.38) / (0.34 / edge_aa))
                        + 0.24 * lobe * bell((edge - 2.1) / 1.1);
                    c = mix(c, WHITE, unit(rim));
                    (c, alpha + (1. - alpha) * unit(rim + 0.15 * glint))
                };
                if on > 0. {
                    let mut c = gradient;
                    if !p.solid {
                        let shine = unit(-rel * 0.035 - y * 0.055 + 0.2 + velocity * 0.60);
                        let spec = 0.1
                            * self.motion.hover
                            * bell((x - self.motion.pointer) / 11.)
                            * unit((-y - 5.) / 7.)
                            + (0.19 + 0.66 * shine) * bell((sd - 0.40) / (0.42 / edge_aa))
                            + 0.17 * shine * bell((sd - 1.7) / 1.1)
                            + 0.12
                                * self.motion.press
                                * bell((rel - self.motion.contact) / 8.)
                                * unit((-y - 4.) / 8.);
                        c = mix(color, c, 0.96 - 0.34 * unit(1. - sd / 3.5));
                        c = mix(c, WHITE, unit(spec));
                    }
                    color = mix(color, c, on);
                    alpha += (1. - alpha) * on;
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
                        let out = alpha + (1. - alpha) * text;
                        color = mix(color, ink, text / out);
                        alpha = out;
                    }
                }
                alpha *= coverage;
                let mul = |v: f32| (v * alpha + 0.5) as u8;
                px.copy_from_slice(&[
                    mul(color[2]),
                    mul(color[1]),
                    mul(color[0]),
                    ((alpha + (1. - alpha) * shadow) * 255. + 0.5) as u8,
                ]);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
}
