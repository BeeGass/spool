//! Colours of filament: reading them, naming them, and how far apart two of them are.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Written as `#3468B2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// Reads `#3468B2` as well as the printer's `3468B2FF`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        Some(Self([byte(0)?, byte(2)?, byte(4)?]))
    }

    /// The way the printer writes it.
    pub fn for_printer(self) -> String {
        let [r, g, b] = self.0;
        format!("{r:02X}{g:02X}{b:02X}FF")
    }

    /// Light, green to red, blue to yellow, in the colour space OKLab. Distances there match what an eye
    /// sees, which distances between red, green and blue do not.
    fn lab(self) -> [f32; 3] {
        let [r, g, b] = self.0.map(|c| shine(f32::from(c) / 255.0));
        let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        [
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        ]
    }

    /// 0 for the same colour, about 1 between black and white.
    pub fn distance(self, other: Self) -> f32 {
        let (a, b) = (self.lab(), other.lab());
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt()
    }

    /// Whether an eye would call both the same colour of filament.
    pub fn matches(self, other: Self) -> bool {
        self.distance(other) < 0.06
    }

    /// Whether dark writing reads better on it than light writing.
    pub fn is_light(self) -> bool {
        self.lab()[0] > 0.62
    }

    /// The everyday word for it, in small letters.
    pub fn name(self) -> &'static str {
        const NAMES: [(&str, u32); 24] = [
            ("black", 0x00_00_00),
            ("black", 0x1C_1C_1C),
            ("dark grey", 0x4A_4A_4A),
            ("grey", 0x8C_8C_8C),
            ("light grey", 0xC6_C6_C6),
            ("white", 0xFF_FF_FF),
            ("white", 0xE9_E6_DD),
            ("red", 0xD0_20_24),
            ("dark red", 0x7A_1C_22),
            ("orange", 0xF2_78_1E),
            ("yellow", 0xF6_D3_2B),
            ("green", 0x2E_9A_48),
            ("light green", 0x8E_D0_5A),
            ("dark green", 0x1E_4A_30),
            ("turquoise", 0x2A_B5_B0),
            ("light blue", 0x7E_B8_E8),
            ("blue", 0x34_68_B2),
            ("dark blue", 0x1A_2A_5E),
            ("purple", 0x7A_3E_A8),
            ("pink", 0xEE_7F_B0),
            ("brown", 0x6E_44_28),
            ("beige", 0xD9_BE_94),
            ("gold", 0xC4_9A_3A),
            ("silver", 0xA9_AC_B0),
        ];
        NAMES
            .iter()
            .map(|(name, rgb)| {
                let [_, r, g, b] = rgb.to_be_bytes();
                (*name, self.distance(Self([r, g, b])))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or("grey", |(name, _)| name)
    }
}

/// How much light a screen gives for a part of a colour. The standard has a power of 2.4 there. The phone
/// would have to load that function for nothing else, and this curve is nowhere further than 0.002 from it.
fn shine(c: f32) -> f32 {
    c * (c * (c * 0.305_306_01 + 0.682_171_1) + 0.012_522_878)
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02X}{g:02X}{b:02X}")
    }
}

impl From<Rgb> for String {
    fn from(rgb: Rgb) -> Self {
        rgb.to_string()
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text).ok_or_else(|| format!("{text} is not a colour"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_curve_is_close_to_the_standard() {
        for c in 0..=255_u8 {
            let c = f32::from(c) / 255.0;
            let standard = if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            let away = (shine(c) - standard).abs();
            assert!(away < 0.002, "{away} at {c}");
        }
    }

    #[test]
    fn both_ways_of_writing_a_colour_are_read() {
        assert_eq!(Rgb::parse("3468B2FF"), Some(Rgb([0x34, 0x68, 0xB2])));
        assert_eq!(Rgb::parse("#3468b2"), Some(Rgb([0x34, 0x68, 0xB2])));
        assert_eq!(Rgb([0x34, 0x68, 0xB2]).for_printer(), "3468B2FF");
        for wrong in ["", "#12", "zzzzzz", "ééé", "3468B2F"] {
            assert_eq!(Rgb::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn colours_have_the_names_people_use() {
        for (colour, name) in [
            ("#161616", "black"),
            ("#FFFFFF", "white"),
            ("#F2EFE6", "white"),
            ("#3468B2", "blue"),
            ("#C12E1F", "red"),
            ("#8E9089", "grey"),
            ("#F4EE2A", "yellow"),
        ] {
            assert_eq!(Rgb::parse(colour).map(Rgb::name), Some(name), "{colour}");
        }
    }

    #[test]
    fn the_nearest_colour_is_the_one_an_eye_would_choose() {
        let black = Rgb([0, 0, 0]);
        let soft_black = Rgb([0x16, 0x16, 0x16]);
        let white = Rgb([0xFF, 0xFF, 0xFF]);
        assert!(black.distance(white) > 0.9);
        assert!(black.distance(soft_black) < black.distance(white));
        assert!(white.matches(Rgb([0xF5, 0xF4, 0xF0])));
        assert!(!black.matches(white));
    }
}
