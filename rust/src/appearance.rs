//! Custom look of the lyrics bar: colours, corners, font. Whatever is stored or typed goes through `sanitize`.

use serde_json::{json, Value};

pub const MAX_RADIUS: f64 = 40.0;
pub const WEIGHTS: [u16; 3] = [400, 600, 800];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(hex: &str) -> Option<Self> {
        let digits = hex.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let n = u32::from_str_radix(digits, 16).ok()?;
        Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
    }
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
    pub fn luminance(self) -> f64 {
        let linear = |c: u8| {
            let s = c as f64 / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }
}

/// WCAG contrast ratio, 1 (same) to 21 (black on white).
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    /// Line being sung
    pub active: Rgb,
    /// Other lines and the track badge
    pub text: Rgb,
    /// Equalizer icon and glow
    pub accent: Rgb,
    pub background: Rgb,
    pub radius: f64,
    pub weight: u16,
    /// "" = system default
    pub font_family: String,
}

impl Default for Appearance {
    fn default() -> Self {
        let [active, text, accent, background] = PRESETS[0].1;
        Self { active, text, accent, background, radius: 18.0, weight: 600, font_family: String::new() }
    }
}

/// (key of the name, [active, text, accent, background])
pub const PRESETS: [(&str, [Rgb; 4]); 6] = [
    ("presetDefault", [Rgb(0xff, 0xff, 0xff), Rgb(0xe2, 0xe8, 0xf0), Rgb(0x6e, 0xe7, 0xb7), Rgb(0x0e, 0x11, 0x18)]),
    ("presetAmber", [Rgb(0xff, 0xd1, 0x66), Rgb(0xf3, 0xe3, 0xc3), Rgb(0xff, 0x9f, 0x43), Rgb(0x1c, 0x14, 0x09)]),
    ("presetSakura", [Rgb(0xff, 0xb3, 0xd1), Rgb(0xf7, 0xdf, 0xe9), Rgb(0xff, 0x7e, 0xb6), Rgb(0x26, 0x12, 0x1d)]),
    ("presetOcean", [Rgb(0x7f, 0xdc, 0xff), Rgb(0xd3, 0xe8, 0xf5), Rgb(0x38, 0xbd, 0xf8), Rgb(0x07, 0x19, 0x2b)]),
    ("presetLime", [Rgb(0xd9, 0xff, 0x5c), Rgb(0xe3, 0xea, 0xd2), Rgb(0xa3, 0xe6, 0x35), Rgb(0x10, 0x15, 0x0a)]),
    ("presetPaper", [Rgb(0x1d, 0x1a, 0x16), Rgb(0x4a, 0x43, 0x3a), Rgb(0xb4, 0x53, 0x2a), Rgb(0xf6, 0xf1, 0xe7)]),
];

/// A number that may have been stored as text.
pub fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

pub fn sanitize_font(name: &str) -> String {
    let kept: String = name.chars().filter(|c| c.is_alphanumeric() || " ._-".contains(*c)).collect();
    kept.trim().chars().take(80).collect::<String>().trim_end().to_string()
}

impl Appearance {
    pub fn sanitize(value: &Value) -> Self {
        let d = Self::default();
        let color = |key: &str, or: Rgb| value[key].as_str().and_then(Rgb::parse).unwrap_or(or);
        Self {
            active: color("activeColor", d.active),
            text: color("textColor", d.text),
            accent: color("accentColor", d.accent),
            background: color("bgColor", d.background),
            radius: number(&value["radius"]).map_or(d.radius, |r| r.clamp(0.0, MAX_RADIUS).round()),
            weight: number(&value["weight"]).and_then(|w| WEIGHTS.into_iter().find(|k| *k as f64 == w)).unwrap_or(d.weight),
            font_family: value["fontFamily"].as_str().map(sanitize_font).unwrap_or_default(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "activeColor": self.active.hex(), "textColor": self.text.hex(), "accentColor": self.accent.hex(), "bgColor": self.background.hex(),
            "radius": self.radius as i64, "weight": self.weight, "fontFamily": self.font_family,
        })
    }

    pub fn colors(&self) -> [Rgb; 4] {
        [self.active, self.text, self.accent, self.background]
    }

    pub fn with_colors(&self, [active, text, accent, background]: [Rgb; 4]) -> Self {
        Self { active, text, accent, background, ..self.clone() }
    }

    /// Shadow around the letters: the opposite of the letter colour, so it always separates them.
    pub fn outline(&self) -> Rgb {
        if self.active.luminance() > 0.35 { Rgb(0, 0, 0) } else { Rgb(255, 255, 255) }
    }

    /// The letters can hardly be read on this background.
    pub fn is_low_contrast(&self) -> bool {
        contrast_ratio(self.active, self.background).min(contrast_ratio(self.text, self.background)) < 3.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anything_becomes_a_usable_look() {
        for bad in [json!(null), json!([]), json!("x"), json!({ "activeColor": "red", "radius": null, "weight": 500, "fontFamily": 3 }), json!({ "bgColor": "#12345", "radius": "abc", "weight": [] })] {
            assert_eq!(Appearance::sanitize(&bad), Appearance::default(), "{bad}");
        }
        let look = Appearance::sanitize(&json!({ "activeColor": "#ABCDEF", "radius": "99", "weight": "800", "fontFamily": " Noto Sans\"; } * { x" }));
        assert_eq!((look.active, look.radius, look.weight, look.font_family.as_str()), (Rgb(0xab, 0xcd, 0xef), 40.0, 800, "Noto Sans    x"));
    }

    #[test]
    fn storing_and_reading_gives_the_same() {
        for (_, colors) in PRESETS {
            let look = Appearance { radius: 7.0, weight: 400, font_family: "微軟正黑體".into(), ..Appearance::default() }.with_colors(colors);
            assert_eq!(Appearance::sanitize(&look.to_json()), look);
        }
    }

    #[test]
    fn presets_are_readable_and_the_shadow_contrasts() {
        for (name, colors) in PRESETS {
            let look = Appearance::default().with_colors(colors);
            assert!(contrast_ratio(look.active, look.background) >= 7.0 && contrast_ratio(look.text, look.background) >= 7.0, "{name}");
            assert!(contrast_ratio(look.active, look.outline()) >= 4.5, "{name}");
        }
        assert!(Appearance::default().with_colors([Rgb(20, 20, 20); 4]).is_low_contrast());
        assert_eq!(contrast_ratio(Rgb(0, 0, 0), Rgb(255, 255, 255)).round(), 21.0);
    }
}
