pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub fn rgb_from_aabbggrr(dword: u32) -> Rgb {
    Rgb {
        r: (dword & 0xFF) as u8,
        g: ((dword >> 8) & 0xFF) as u8,
        b: ((dword >> 16) & 0xFF) as u8,
    }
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
    let white_contrast = (lighter + 0.05) / (darker + 0.05);
    white_contrast < 4.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(rgb: Rgb) -> (u8, u8, u8) {
        (rgb.r, rgb.g, rgb.b)
    }

    #[test]
    fn dword_channel_order() {
        assert_eq!(channels(rgb_from_aabbggrr(0x000000FF)), (255, 0, 0));
        assert_eq!(channels(rgb_from_aabbggrr(0x0000FF00)), (0, 255, 0));
        assert_eq!(channels(rgb_from_aabbggrr(0x00FF0000)), (0, 0, 255));
        assert_eq!(channels(rgb_from_aabbggrr(0xA1B2C3D4)), (0xD4, 0xC3, 0xB2));
    }

    #[test]
    fn capsule_letters_follow_white_contrast() {
        assert!(!capsule_text_is_black(Rgb { r: 0, g: 78, b: 140 }));
        assert!(capsule_text_is_black(Rgb { r: 255, g: 185, b: 0 }));
        assert!(!capsule_text_is_black(Rgb { r: 0, g: 120, b: 212 }));
        assert!(!capsule_text_is_black(Rgb { r: 0, g: 0, b: 0 }));
        assert!(capsule_text_is_black(Rgb {
            r: 255,
            g: 255,
            b: 255
        }));
    }
}
