// auga -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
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
        let lowered = text.trim().to_lowercase();

        if let Some(hex) = lowered.strip_prefix('#') {
            if !hex.chars().all(|character| character.is_ascii_hexdigit()) {
                return None;
            }

            let byte = |pair: &str| u8::from_str_radix(pair, 16).ok();

            return match hex.len() {
                3 => {
                    let mut digits = hex
                        .chars()
                        .map(|character| character.to_digit(16).map(|digit| (digit * 17) as u8));

                    Some(Self::new(digits.next()??, digits.next()??, digits.next()??))
                }
                6 | 8 => Some(Self::new(
                    byte(&hex[0..2])?,
                    byte(&hex[2..4])?,
                    byte(&hex[4..6])?,
                )),
                _ => None,
            };
        }

        match lowered.as_str() {
            "white" => Some(Self::WHITE),
            "black" => Some(Self::BLACK),
            "red" => Some(Self::new(255, 0, 0)),
            "green" => Some(Self::new(0, 128, 0)),
            "blue" => Some(Self::new(0, 0, 255)),
            "yellow" => Some(Self::new(255, 255, 0)),
            "orange" => Some(Self::new(255, 165, 0)),
            "purple" => Some(Self::new(128, 0, 128)),
            "cyan" | "aqua" => Some(Self::new(0, 255, 255)),
            "magenta" | "fuchsia" => Some(Self::new(255, 0, 255)),
            "grey" | "gray" => Some(Self::new(128, 128, 128)),
            "silver" => Some(Self::new(192, 192, 192)),
            "teal" => Some(Self::new(0, 128, 128)),
            "gold" => Some(Self::new(255, 215, 0)),
            "sky" | "skyblue" => Some(Self::new(135, 206, 235)),
            "transparent" => Some(Self::BLACK),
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

    /// The same colour as CSS `rgba()`, with `opacity` folded in — the one
    /// conversion the generated stylesheet needs.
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
