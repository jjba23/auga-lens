// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! One colour, as the picker reads it and writes it.
//!
//! A colour is three bytes and nothing else: the capture gives the bytes, the
//! clipboard gets a string, and the stylesheet gets the same bytes as CSS.  The
//! HSL conversion is the standard one — hue in degrees, saturation and
//! lightness in percent — so `#336699` reads the way every picker's readout
//! reads.
//!
//! A *settings* colour is a little more than three bytes: a palette is written
//! the way CSS writes it — `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`,
//! a handful of names — and an alpha is what makes a translucent card a
//! translucent card.  [`Colour::parse_css`] reads all of those and keeps the
//! alpha; [`Colour::parse`] is the same reader with the alpha dropped, for the
//! picker, which copies the opaque colour the screen shows.

use crate::ColourFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colour {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Colour {
    pub const WHITE: Self = Self {
        red: 255,
        green: 255,
        blue: 255,
    };
    pub const BLACK: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
    };

    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    /// Read a colour written as `#rgb`, `#rrggbb`, `#rrggbbaa` or one of the
    /// handful of CSS names a palette is usually written with.  The alpha byte
    /// is accepted and dropped: a colour this program copies is the opaque
    /// colour the screen shows.
    pub fn parse(text: &str) -> Option<Self> {
        Self::parse_css(text).map(|(colour, _)| colour)
    }

    /// Read a CSS colour and keep its alpha along: `#rgb`, `#rgba`,
    /// `#rrggbb`, `#rrggbbaa`, `rgb(...)`, `rgba(...)` (with commas, or CSS
    /// Color 4's spaces and `/`), a percentage per channel, and the names
    /// below.  Answer the colour and its alpha in `0.0`–`1.0`.
    pub fn parse_css(text: &str) -> Option<(Self, f64)> {
        let lowered = text.trim().to_lowercase();

        if let Some(hex) = lowered.strip_prefix('#') {
            if !hex.chars().all(|character| character.is_ascii_hexdigit()) {
                return None;
            }

            let byte = |pair: &str| u8::from_str_radix(pair, 16).ok();
            let digit = |character: char| character.to_digit(16).map(|digit| (digit * 17) as u8);
            let mut characters = hex.chars();

            return match hex.len() {
                3 => Some((
                    Self::new(
                        characters.next().and_then(digit)?,
                        characters.next().and_then(digit)?,
                        characters.next().and_then(digit)?,
                    ),
                    1.0,
                )),
                4 => Some((
                    Self::new(
                        characters.next().and_then(digit)?,
                        characters.next().and_then(digit)?,
                        characters.next().and_then(digit)?,
                    ),
                    f64::from(characters.next().and_then(digit)?) / 255.0,
                )),
                6 | 8 => {
                    let colour = Self::new(byte(&hex[0..2])?, byte(&hex[2..4])?, byte(&hex[4..6])?);
                    let alpha = if hex.len() == 8 {
                        f64::from(byte(&hex[6..8])?) / 255.0
                    } else {
                        1.0
                    };

                    Some((colour, alpha))
                }
                _ => None,
            };
        }

        if let Some(open) = lowered.find('(')
            && lowered.ends_with(')')
            && matches!(lowered[..open].trim(), "rgb" | "rgba" | "hsl" | "hsla")
        {
            let function = lowered[..open].trim();
            let body = &lowered[open + 1..lowered.len() - 1];
            // Commas and whitespace are one separator, and CSS Color 4's `/`
            // before the alpha is the same separator again.
            let parts: Vec<&str> = body
                .split(|character: char| {
                    character == ',' || character == '/' || character.is_whitespace()
                })
                .filter(|part| !part.is_empty())
                .collect();

            if !matches!(function, "rgb" | "rgba") {
                return None;
            }

            if parts.len() != 3 && parts.len() != 4 {
                return None;
            }

            let channel = |part: &str| -> Option<f64> {
                if let Some(percent) = part.strip_suffix('%') {
                    Some(percent.trim().parse::<f64>().ok()?.clamp(0.0, 100.0) * 255.0 / 100.0)
                } else {
                    Some(part.parse::<f64>().ok()?.clamp(0.0, 255.0))
                }
            };
            let alpha = |part: &str| -> Option<f64> {
                if let Some(percent) = part.strip_suffix('%') {
                    Some(percent.trim().parse::<f64>().ok()?.clamp(0.0, 100.0) / 100.0)
                } else {
                    Some(part.parse::<f64>().ok()?.clamp(0.0, 1.0))
                }
            };
            let red = channel(parts[0])?;
            let green = channel(parts[1])?;
            let blue = channel(parts[2])?;
            let alpha = match parts.get(3) {
                Some(part) => alpha(part)?,
                None => 1.0,
            };

            return Some((
                Self::new(red.round() as u8, green.round() as u8, blue.round() as u8),
                alpha,
            ));
        }

        let named = |colour: Self| Some((colour, 1.0));

        match lowered.as_str() {
            "white" => named(Self::WHITE),
            "black" => named(Self::BLACK),
            "red" => named(Self::new(255, 0, 0)),
            "green" => named(Self::new(0, 128, 0)),
            "lime" => named(Self::new(0, 255, 0)),
            "blue" => named(Self::new(0, 0, 255)),
            "yellow" => named(Self::new(255, 255, 0)),
            "orange" => named(Self::new(255, 165, 0)),
            "purple" => named(Self::new(128, 0, 128)),
            "cyan" | "aqua" => named(Self::new(0, 255, 255)),
            "magenta" | "fuchsia" => named(Self::new(255, 0, 255)),
            "grey" | "gray" => named(Self::new(128, 128, 128)),
            "silver" => named(Self::new(192, 192, 192)),
            "maroon" => named(Self::new(128, 0, 0)),
            "olive" => named(Self::new(128, 128, 0)),
            "navy" => named(Self::new(0, 0, 128)),
            "teal" => named(Self::new(0, 128, 128)),
            "gold" => named(Self::new(255, 215, 0)),
            "sky" | "skyblue" => named(Self::new(135, 206, 235)),
            "pink" => named(Self::new(255, 192, 203)),
            "coral" => named(Self::new(255, 127, 80)),
            "salmon" => named(Self::new(250, 128, 114)),
            "crimson" => named(Self::new(220, 20, 60)),
            "indigo" => named(Self::new(75, 0, 130)),
            "violet" => named(Self::new(238, 130, 238)),
            "brown" => named(Self::new(165, 42, 42)),
            "tan" => named(Self::new(210, 180, 140)),
            "beige" => named(Self::new(245, 245, 220)),
            "ivory" => named(Self::new(255, 255, 240)),
            "lavender" => named(Self::new(230, 230, 250)),
            "turquoise" => named(Self::new(64, 224, 208)),
            "slate" => named(Self::new(112, 128, 144)),
            "whitesmoke" => named(Self::new(245, 245, 245)),
            "gainsboro" => named(Self::new(220, 220, 220)),
            "transparent" => Some((Self::BLACK, 0.0)),
            _ => None,
        }
    }

    /// `#rrggbb`: what the clipboard gets in `hex`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }

    /// `rgb(r, g, b)`.
    pub fn rgb(self) -> String {
        format!("rgb({}, {}, {})", self.red, self.green, self.blue)
    }

    /// Hue in degrees and the two percentages, each rounded to a whole number.
    /// A grey has no hue, and answers 0.
    pub fn hsl_parts(self) -> (i32, i32, i32) {
        let red = f64::from(self.red) / 255.0;
        let green = f64::from(self.green) / 255.0;
        let blue = f64::from(self.blue) / 255.0;
        let maximum = red.max(green).max(blue);
        let minimum = red.min(green).min(blue);
        let difference = maximum - minimum;
        let lightness = (maximum + minimum) / 2.0;

        if difference <= f64::EPSILON {
            return (0, 0, (lightness * 100.0).round() as i32);
        }

        let saturation = difference / (1.0 - (2.0 * lightness - 1.0).abs());
        let hue = if maximum == red {
            ((green - blue) / difference).rem_euclid(6.0)
        } else if maximum == green {
            (blue - red) / difference + 2.0
        } else {
            (red - green) / difference + 4.0
        };

        (
            ((hue * 60.0).round() as i32).rem_euclid(360),
            (saturation * 100.0).round().clamp(0.0, 100.0) as i32,
            (lightness * 100.0).round().clamp(0.0, 100.0) as i32,
        )
    }

    /// `hsl(h, s%, l%)`.
    pub fn hsl(self) -> String {
        let (hue, saturation, lightness) = self.hsl_parts();

        format!("hsl({hue}, {saturation}%, {lightness}%)")
    }

    /// The colour in the format a settings file or a picker picked.
    pub fn format(self, format: ColourFormat) -> String {
        match format {
            ColourFormat::Hex => self.hex(),
            ColourFormat::Rgb => self.rgb(),
            ColourFormat::Hsl => self.hsl(),
        }
    }

    /// The colour as CSS: `#rrggbb` when it is opaque, `rgba()` when it is
    /// not — the one conversion the generated stylesheet needs.
    pub fn css(self, alpha: f64) -> String {
        if alpha >= 0.9995 {
            self.hex()
        } else {
            self.rgba(alpha)
        }
    }

    /// The same colour as CSS `rgba()`, with `opacity` folded in.
    pub fn rgba(self, opacity: f64) -> String {
        format!(
            "rgba({}, {}, {}, {:.3})",
            self.red,
            self.green,
            self.blue,
            opacity.clamp(0.0, 1.0)
        )
    }

    /// The text colour that stays readable on a chip painted in this colour.
    pub fn contrast(self) -> Self {
        let luminance = (0.299 * f64::from(self.red)
            + 0.587 * f64::from(self.green)
            + 0.114 * f64::from(self.blue))
            / 255.0;

        if luminance > 0.55 {
            Self::BLACK
        } else {
            Self::WHITE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Colour;
    use crate::ColourFormat;

    #[test]
    fn a_colour_reads_every_spelling_a_palette_uses() {
        assert_eq!(Colour::parse("#ffd166"), Some(Colour::new(255, 209, 102)));
        assert_eq!(Colour::parse("#fc0"), Some(Colour::new(255, 204, 0)));
        assert_eq!(Colour::parse("#ffd166cc"), Some(Colour::new(255, 209, 102)));
        assert_eq!(Colour::parse("White"), Some(Colour::WHITE));
        assert_eq!(Colour::parse("black"), Some(Colour::BLACK));
        assert_eq!(Colour::parse("#gggggg"), None);
        assert_eq!(Colour::parse("#ff"), None);
        assert_eq!(Colour::parse("chartreuse"), None);
    }

    #[test]
    fn a_css_colour_keeps_its_alpha_and_reads_the_forms_a_palette_uses() {
        assert_eq!(
            Colour::parse_css("#ffd166"),
            Some((Colour::new(255, 209, 102), 1.0))
        );
        assert_eq!(
            Colour::parse_css("#ffd166cc"),
            Some((Colour::new(255, 209, 102), 0.8))
        );
        assert_eq!(
            Colour::parse_css("#fc08"),
            Some((Colour::new(255, 204, 0), 136.0 / 255.0))
        );
        assert_eq!(
            Colour::parse_css("rgba(18, 24, 38, 0.72)"),
            Some((Colour::new(18, 24, 38), 0.72))
        );
        assert_eq!(
            Colour::parse_css("rgb(18, 24, 38)"),
            Some((Colour::new(18, 24, 38), 1.0))
        );
        assert_eq!(
            Colour::parse_css("rgb(18 24 38 / 50%)"),
            Some((Colour::new(18, 24, 38), 0.5))
        );
        assert_eq!(
            Colour::parse_css("rgba(100%, 0%, 50%, 0.25)"),
            Some((Colour::new(255, 0, 128), 0.25))
        );
        assert_eq!(Colour::parse_css("transparent"), Some((Colour::BLACK, 0.0)));
        assert_eq!(Colour::parse_css("hsl(0, 100%, 50%)"), None);
        assert_eq!(Colour::parse_css("rgba(1, 2)"), None);
        assert_eq!(Colour::parse_css("rgba(1, 2, 3, much)"), None);
        // `parse` is the same reader with the alpha dropped.
        assert_eq!(
            Colour::parse("rgba(18, 24, 38, 0.72)"),
            Some(Colour::new(18, 24, 38))
        );
    }

    #[test]
    fn a_colour_writes_itself_as_css_with_or_without_alpha() {
        let colour = Colour::new(24, 27, 34);

        assert_eq!(colour.css(1.0), "#181b22");
        assert_eq!(colour.css(0.94), "rgba(24, 27, 34, 0.940)");
        assert_eq!(colour.css(0.0), "rgba(24, 27, 34, 0.000)");
    }

    #[test]
    fn a_colour_writes_itself_three_ways() {
        let colour = Colour::new(51, 102, 153);

        assert_eq!(colour.hex(), "#336699");
        assert_eq!(colour.rgb(), "rgb(51, 102, 153)");
        // 51, 102, 153 is a blue at 210 degrees, half saturated, forty percent
        // light.
        assert_eq!(colour.hsl(), "hsl(210, 50%, 40%)");
        assert_eq!(colour.format(ColourFormat::Hex), "#336699");
        assert_eq!(colour.format(ColourFormat::Rgb), "rgb(51, 102, 153)");
        assert_eq!(colour.format(ColourFormat::Hsl), "hsl(210, 50%, 40%)");
    }

    #[test]
    fn the_primaries_and_the_greys_land_where_the_eye_expects() {
        assert_eq!(Colour::new(255, 0, 0).hsl(), "hsl(0, 100%, 50%)");
        assert_eq!(Colour::new(0, 255, 0).hsl(), "hsl(120, 100%, 50%)");
        assert_eq!(Colour::new(0, 0, 255).hsl(), "hsl(240, 100%, 50%)");
        assert_eq!(Colour::WHITE.hsl(), "hsl(0, 0%, 100%)");
        assert_eq!(Colour::BLACK.hsl(), "hsl(0, 0%, 0%)");
        assert_eq!(Colour::new(128, 128, 128).hsl(), "hsl(0, 0%, 50%)");
    }

    #[test]
    fn a_colour_folds_into_css_and_says_which_text_stays_readable() {
        assert_eq!(
            Colour::new(24, 27, 34).rgba(0.94),
            "rgba(24, 27, 34, 0.940)"
        );
        assert_eq!(Colour::new(24, 27, 34).rgba(4.0), "rgba(24, 27, 34, 1.000)");
        assert_eq!(Colour::WHITE.contrast(), Colour::BLACK);
        assert_eq!(Colour::BLACK.contrast(), Colour::WHITE);
        assert_eq!(Colour::new(255, 215, 0).contrast(), Colour::BLACK);
    }
}
