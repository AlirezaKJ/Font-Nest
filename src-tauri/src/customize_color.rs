//! Colors as themes and mods write them, and the WCAG contrast arithmetic that decides whether
//! text stays readable on them.
//!
//! A color is `#rrggbb` or `#rrggbbaa`. Translucent colors are allowed anywhere a theme paints,
//! so contrast is never measured against a translucent color directly: whatever sits behind it is
//! composited first, and a check is only as good as what it knows about that backdrop. Callers
//! pass every backdrop a surface can end up over (a known color, samples along a gradient, the
//! darkest and lightest parts of an image), and the check keeps the worst ratio.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// WCAG 2.2 AA for normal-size text.
pub const AA_TEXT: f64 = 4.5;
/// WCAG 2.2 AA for large text and for non-text indicators such as focus rings.
pub const AA_LARGE_OR_UI: f64 = 3.0;

/// An sRGB color with straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a color; write it as #rrggbb or #rrggbbaa")]
pub struct ColorParseError(String);

impl Color {
    pub const BLACK: Self = Self::opaque(0, 0, 0);
    pub const WHITE: Self = Self::opaque(255, 255, 255);

    #[must_use]
    pub const fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[must_use]
    pub const fn is_opaque(self) -> bool {
        self.a == 255
    }

    /// Parses `#rrggbb` or `#rrggbbaa`. Shorthand and named colors are refused on purpose: a
    /// file someone edits by hand should say exactly one thing.
    ///
    /// # Errors
    ///
    /// Returns [`ColorParseError`] for anything else.
    pub fn parse_hex(text: &str) -> Result<Self, ColorParseError> {
        let invalid = || ColorParseError(text.chars().take(32).collect());
        let digits = text.strip_prefix('#').ok_or_else(invalid)?;
        if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
            return Err(invalid());
        }
        let byte =
            |index: usize| u8::from_str_radix(&digits[index..index + 2], 16).map_err(|_| invalid());
        Ok(Self {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if digits.len() == 8 { byte(6)? } else { 255 },
        })
    }

    /// Parses the two forms the shipped stylesheet uses: hex, and `rgb(r g b / a%)`.
    #[must_use]
    pub fn parse_css(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.starts_with('#') {
            return Self::parse_hex(text).ok();
        }
        let inner = text.strip_prefix("rgb(")?.strip_suffix(')')?;
        let (channels, alpha) = match inner.split_once('/') {
            Some((channels, alpha)) => (channels, Some(alpha.trim())),
            None => (inner, None),
        };
        let mut parts = channels.split_whitespace().map(str::parse::<u8>);
        let (r, g, b) = (
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        );
        if parts.next().is_some() {
            return None;
        }
        let a = match alpha {
            None => 255,
            Some(alpha) => {
                let percent = alpha.strip_suffix('%')?.parse::<f64>().ok()?;
                to_channel(percent / 100.0 * 255.0)
            }
        };
        Some(Self { r, g, b, a })
    }

    /// Relative luminance as WCAG defines it. Alpha is ignored; composite first.
    #[must_use]
    pub fn relative_luminance(self) -> f64 {
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// `self` painted over `backdrop`, which is treated as opaque.
    #[must_use]
    pub fn over(self, backdrop: Self) -> Self {
        let alpha = f64::from(self.a) / 255.0;
        let mix = |top: u8, bottom: u8| {
            to_channel(f64::from(top).mul_add(alpha, f64::from(bottom) * (1.0 - alpha)))
        };
        Self::opaque(
            mix(self.r, backdrop.r),
            mix(self.g, backdrop.g),
            mix(self.b, backdrop.b),
        )
    }

    /// The color `t` of the way from `self` to `other` (0 to 1), interpolated in sRGB with
    /// premultiplied alpha, which is how a browser draws a gradient between legacy colors.
    #[must_use]
    pub fn mix(self, other: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let (a0, a1) = (f64::from(self.a) / 255.0, f64::from(other.a) / 255.0);
        let alpha = a0 + (a1 - a0) * t;
        if alpha <= f64::EPSILON {
            return Self { a: 0, ..self };
        }
        let channel = |c0: u8, c1: u8| {
            let premultiplied = (f64::from(c0) * a0).mul_add(1.0 - t, f64::from(c1) * a1 * t);
            to_channel(premultiplied / alpha)
        };
        Self {
            r: channel(self.r, other.r),
            g: channel(self.g, other.g),
            b: channel(self.b, other.b),
            a: to_channel(alpha * 255.0),
        }
    }

    /// The CSS this color is written as.
    #[must_use]
    pub fn css(self) -> String {
        if self.is_opaque() {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.css())
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.css())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_hex(&text).map_err(serde::de::Error::custom)
    }
}

/// WCAG contrast ratio between two opaque colors, from 1 to 21. Never rounded: 4.49 fails 4.5.
#[must_use]
pub fn contrast_ratio(first: Color, second: Color) -> f64 {
    let (a, b) = (first.relative_luminance(), second.relative_luminance());
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

/// The worst contrast `text` gets on `surface` over any of `backdrops`.
///
/// An opaque surface hides its backdrop, so only the surface counts. A translucent one is
/// composited over each backdrop first. Translucent text is composited over the result.
#[must_use]
pub fn worst_contrast(text: Color, surface: Color, backdrops: &[Color]) -> f64 {
    let ratio_on = |ground: Color| {
        let surface = surface.over(ground);
        contrast_ratio(text.over(surface), surface)
    };
    if surface.is_opaque() || backdrops.is_empty() {
        return ratio_on(Color::opaque(surface.r, surface.g, surface.b));
    }
    backdrops
        .iter()
        .map(|&ground| ratio_on(ground))
        .fold(f64::INFINITY, f64::min)
}

/// Whether a ratio meets a threshold. Kept in one place so the comparison never drifts into
/// rounding: WCAG thresholds are exact.
#[must_use]
pub fn meets(ratio: f64, threshold: f64) -> bool {
    ratio >= threshold
}

fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Rounds a computed channel back into a byte.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to 0..=255 first.
fn to_channel(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses_with_and_without_alpha_and_refuses_everything_else() {
        assert_eq!(Color::parse_hex("#ff8000"), Ok(Color::opaque(255, 128, 0)));
        assert_eq!(Color::parse_hex("#ff800080").map(|color| color.a), Ok(128));
        for bad in [
            "ff8000", "#f80", "#ff80001", "#gg8000", "red", "#ff800é", "",
        ] {
            assert!(Color::parse_hex(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn the_stylesheet_rgb_form_parses() {
        assert_eq!(
            Color::parse_css("rgb(239 238 232 / 78%)"),
            Some(Color {
                r: 239,
                g: 238,
                b: 232,
                a: 199
            })
        );
        assert_eq!(Color::parse_css("rgb(1 2 3)"), Some(Color::opaque(1, 2, 3)));
        assert_eq!(Color::parse_css("rgba(1, 2, 3, 0.5)"), None);
    }

    #[test]
    fn contrast_matches_the_wcag_reference_values() {
        assert!((contrast_ratio(Color::BLACK, Color::WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast_ratio(Color::WHITE, Color::WHITE) - 1.0).abs() < 1e-9);
        // #767676 on white is the classic just-passing gray.
        let gray = Color::opaque(0x76, 0x76, 0x76);
        assert!(meets(contrast_ratio(gray, Color::WHITE), AA_TEXT));
        let lighter = Color::opaque(0x77, 0x77, 0x77);
        assert!(!meets(contrast_ratio(lighter, Color::WHITE), AA_TEXT));
    }

    #[test]
    fn a_translucent_surface_is_judged_by_its_worst_backdrop() {
        let text = Color::WHITE;
        let glass = Color::parse_hex("#00000066").expect("a color");
        let on_black = worst_contrast(text, glass, &[Color::BLACK]);
        let on_both = worst_contrast(text, glass, &[Color::BLACK, Color::WHITE]);
        assert!(meets(on_black, AA_TEXT));
        assert!(!meets(on_both, AA_TEXT), "white glass behind white text");
        assert!(on_both < on_black);
    }

    #[test]
    fn an_opaque_surface_ignores_its_backdrop() {
        let text = Color::opaque(20, 20, 20);
        let surface = Color::WHITE;
        assert!(
            (worst_contrast(text, surface, &[Color::BLACK]) - contrast_ratio(text, surface)).abs()
                < 1e-9
        );
    }

    #[test]
    fn mixing_interpolates_premultiplied() {
        let red = Color::opaque(255, 0, 0);
        let clear = Color {
            r: 0,
            g: 0,
            b: 255,
            a: 0,
        };
        // Fading to transparent keeps the hue rather than passing through gray.
        let halfway = red.mix(clear, 0.5);
        assert_eq!((halfway.r, halfway.g, halfway.b), (255, 0, 0));
        assert_eq!(halfway.a, 128);
        assert_eq!(red.mix(Color::WHITE, 0.0), red);
        assert_eq!(red.mix(Color::WHITE, 1.0), Color::WHITE);
    }

    #[test]
    fn colors_write_back_as_they_were_read() {
        for text in ["#0a0b0c", "#0a0b0c80"] {
            assert_eq!(Color::parse_hex(text).expect("a color").css(), text);
        }
    }
}
