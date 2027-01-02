// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The stylesheet every AugaLens surface wears.
//!
//! A palette described in Scheme becomes CSS once: the OSD card, the key HUD
//! and the lens readout are GTK widgets, so the colours, the radius, the
//! opacity, the material and the font a settings file names are a stylesheet
//! rather than a paint call.  A stylesheet of the user's own (`#:style-css`)
//! is appended after it, so the generated rules are a starting point and never
//! the last word.
//!
//! Two things a GTK surface cannot do on its own are worth saying plainly:
//!
//! - *A translucent card needs a colour that carries an alpha.*  A palette is
//!   written the way CSS writes it — `rgba(18, 24, 38, 0.72)`, `#181b22cc`,
//!   `rgb(18 24 38 / 70%)`, a name — and `#:opacity` multiplies whatever alpha
//!   the colour carries.
//! - *A real blur of what is behind a card is the compositor's job.*  The
//!   `glass` material draws the frosted look a GTK surface can draw — a
//!   translucent wash, a gradient across the card, a specular top line and an
//!   inner rim — and the README has the layer rules that ask niri, Hyprland or
//!   KWin to blur what is behind it.

use std::cell::RefCell;
use std::fmt::Write;

use gtk::gdk;
use gtk4 as gtk;

use crate::colour::Colour;
use crate::settings::Settings;

/// The number of pixels a card with a shadow keeps around itself for the
/// shadow to fall into: the soft edge is drawn inside the surface, so the
/// window has to be that much bigger than the card.
pub const SHADOW_PAD: i32 = 14;

thread_local! {
    /// The provider this process installed.  A reload replaces it, because
    /// two providers on one display would both still be applied.
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// One colour read from the settings: the colour and alpha it resolved to (for
/// derived values such as the ink on an accent pill) and the CSS to paint it
/// with.  A colour this program cannot parse is passed through in the settings
/// file's own words, so a value GTK understands but this reader does not is
/// left to GTK rather than replaced with the default.
fn ink(text: &str, fallback: Colour) -> (Colour, f64, String) {
    match Colour::parse_css(text) {
        Some((colour, alpha)) => (colour, alpha, colour.css(alpha)),
        None => {
            // A single word like `rebeccapurple` is a CSS named colour GTK
            // knows and this reader does not; anything else that parses as
            // neither is replaced, so a typo cannot make GTK refuse the rule.
            let trimmed = text.trim();

            if !trimmed.is_empty()
                && trimmed
                    .chars()
                    .all(|character| character.is_ascii_alphabetic())
            {
                (fallback, 1.0, trimmed.to_owned())
            } else {
                (fallback, 1.0, fallback.hex())
            }
        }
    }
}

fn rule(css: &mut String, selector: &str, declarations: &[String]) {
    let _ = writeln!(css, "{selector} {{");

    for declaration in declarations.iter().filter(|line| !line.is_empty()) {
        let _ = writeln!(css, "  {declaration}");
    }

    let _ = writeln!(css, "}}");
}

/// The CSS a settings file describes.
pub fn css(settings: &Settings) -> String {
    let (_, _, foreground_css) = ink(&settings.foreground, Colour::new(242, 240, 235));
    let (background, background_alpha, background_raw) =
        ink(&settings.background, Colour::new(24, 27, 34));
    let (accent, accent_alpha, accent_css) = ink(&settings.accent, Colour::new(122, 162, 247));
    let glass = settings.material.is_glass();
    let border = match settings.border_color.as_deref() {
        Some(text) => ink(text, Colour::WHITE).2,
        None if glass => "rgba(255, 255, 255, 0.26)".to_owned(),
        None => "rgba(255, 255, 255, 0.12)".to_owned(),
    };
    // `#:opacity` multiplies the alpha the background colour carries, so
    // `rgba(18, 24, 38, 0.72)` at `#:opacity 0.8` is an alpha of 0.576.  A
    // background this program cannot parse keeps its own words and takes no
    // opacity (there is no alpha to multiply).
    let card = match Colour::parse_css(&settings.background) {
        Some((colour, alpha)) => colour.css(alpha * settings.opacity),
        // A named colour GTK knows and this reader does not is passed through
        // as written; anything that is not a colour at all is the default.
        None if !background_raw.starts_with('#') => background_raw,
        None => background.css(background_alpha * settings.opacity),
    };
    let radius = settings.radius.max(0);
    let border_width = settings.border_width.max(0);
    let border_rule = if border_width > 0 {
        format!("border: {border_width}px solid {border};")
    } else {
        "border: none;".to_owned()
    };
    let font = settings
        .font
        .as_deref()
        .map(|family| format!("font-family: \"{family}\";"))
        .unwrap_or_default();
    let font_size = settings
        .font_size
        .as_deref()
        .map(|size| format!("font-size: {size};"))
        .unwrap_or_default();

    // A shadow needs room inside the surface it is drawn on: the frame around
    // the card is that room, and it is nothing at all without `#:shadow?`.
    let frame_padding = if settings.shadow { SHADOW_PAD } else { 0 };
    let mut shadows: Vec<String> = Vec::new();

    if settings.shadow {
        shadows.push("0 8px 24px rgba(0, 0, 0, 0.30)".to_owned());
    }

    if glass {
        shadows.push("inset 0 1px 0 rgba(255, 255, 255, 0.38)".to_owned());
        shadows.push("inset 0 -1px 0 rgba(255, 255, 255, 0.06)".to_owned());
        shadows.push("inset 0 0 0 1px rgba(255, 255, 255, 0.04)".to_owned());
    }

    let shadow_rule = if shadows.is_empty() {
        String::new()
    } else {
        format!("box-shadow: {};", shadows.join(", "))
    };
    // The frosted wash: light catching the top of the glass, deepening into
    // the card as it goes down.  Drawn over the translucent card colour, it is
    // what a GTK surface can do instead of blurring the desktop behind it.
    let glass_wash = if glass {
        "background-image: linear-gradient(180deg, rgba(255, 255, 255, 0.18) 0%, rgba(255, 255, 255, 0.06) 22%, rgba(255, 255, 255, 0.02) 55%, rgba(0, 0, 0, 0.08) 100%);"
            .to_owned()
    } else {
        String::new()
    };
    let glass_key_wash = if glass {
        "background-image: linear-gradient(180deg, rgba(255, 255, 255, 0.10) 0%, rgba(255, 255, 255, 0.02) 100%);"
            .to_owned()
    } else {
        String::new()
    };
    let key_background = if glass {
        "rgba(255, 255, 255, 0.14)"
    } else {
        "rgba(255, 255, 255, 0.10)"
    };

    let mut css = String::from("/* auga-lens -- generated from the settings file */\n");

    rule(
        &mut css,
        "window.auga-lens-surface",
        &[
            "background-color: transparent;".to_owned(),
            "background-image: none;".to_owned(),
            "box-shadow: none;".to_owned(),
        ],
    );
    rule(
        &mut css,
        ".auga-lens-frame",
        &[format!("padding: {frame_padding}px;")],
    );
    rule(
        &mut css,
        ".auga-lens-card",
        &[
            format!("background-color: {card};"),
            glass_wash,
            format!("color: {foreground_css};"),
            border_rule.clone(),
            format!("border-radius: {radius}px;"),
            shadow_rule,
            font.clone(),
            font_size,
        ],
    );
    rule(
        &mut css,
        ".auga-lens-osd",
        &["padding: 16px 18px;".to_owned()],
    );
    rule(
        &mut css,
        ".auga-lens-osd-icon",
        &[
            format!("color: {foreground_css};"),
            "opacity: 0.92;".to_owned(),
        ],
    );
    // A now-playing card has no level bar, so the play state is what wears the
    // accent: the icon says "playing" in the one colour the desktop asked for.
    rule(
        &mut css,
        ".auga-lens-osd-media .auga-lens-osd-icon",
        &[format!("color: {accent_css};"), "opacity: 1;".to_owned()],
    );
    rule(
        &mut css,
        ".auga-lens-osd-monogram",
        &[
            format!("color: {foreground_css};"),
            "font-weight: 700;".to_owned(),
        ],
    );
    rule(
        &mut css,
        ".auga-lens-osd-value",
        &[
            "font-size: 150%;".to_owned(),
            "font-weight: 700;".to_owned(),
        ],
    );
    rule(
        &mut css,
        ".auga-lens-osd-bar",
        &[
            "background-color: rgba(255, 255, 255, 0.16);".to_owned(),
            "border-radius: 999px;".to_owned(),
            "min-height: 6px;".to_owned(),
        ],
    );
    rule(
        &mut css,
        ".auga-lens-osd-bar-fill",
        &[
            format!("background-color: {accent_css};"),
            "border-radius: 999px;".to_owned(),
            "min-height: 6px;".to_owned(),
        ],
    );
    rule(
        &mut css,
        ".auga-lens-osd-label",
        &["font-size: 85%;".to_owned(), "opacity: 0.72;".to_owned()],
    );
    rule(
        &mut css,
        ".auga-lens-osd-detail",
        &["font-size: 80%;".to_owned(), "opacity: 0.55;".to_owned()],
    );
    rule(
        &mut css,
        ".auga-lens-keyhud",
        &["padding: 10px 14px;".to_owned()],
    );
    rule(
        &mut css,
        ".auga-lens-key",
        &[
            format!("background-color: {key_background};"),
            glass_key_wash,
            format!("color: {foreground_css};"),
            border_rule,
            format!("border-radius: {}px;", (radius - 4).max(0)),
            "padding: 4px 12px;".to_owned(),
            format!("font-size: {}px;", settings.key_hud_size),
            "font-weight: 700;".to_owned(),
            font,
        ],
    );
    rule(
        &mut css,
        ".auga-lens-key-mod",
        &[
            format!("background-color: {};", accent.css(accent_alpha * 0.9)),
            format!("color: {};", accent.contrast().hex()),
            "border-color: transparent;".to_owned(),
        ],
    );
    let _ = writeln!(
        css,
        "@keyframes auga-lens-fade-in {{\n  from {{ opacity: 0; }}\n  to {{ opacity: 1; }}\n}}"
    );
    rule(
        &mut css,
        ".auga-lens-new",
        &["animation: auga-lens-fade-in 140ms ease-out;".to_owned()],
    );

    if let Some(path) = &settings.style_css
        && let Ok(extra) = std::fs::read_to_string(path)
    {
        css.push_str("\n/* the stylesheet #:style-css named */\n");
        css.push_str(&extra);
    }

    css
}

/// Install (or reinstall) the generated stylesheet on the display a running
/// program draws on.  A machine with no display gets nothing: this is called
/// from `activate`, which only runs with one.
pub fn apply(settings: &Settings) {
    let Some(display) = gdk::Display::default() else {
        return;
    };

    let provider = gtk::CssProvider::new();

    provider.load_from_string(&css(settings));

    PROVIDER.with(|slot| {
        let mut slot = slot.borrow_mut();

        if let Some(previous) = slot.take() {
            gtk::style_context_remove_provider_for_display(&display, &previous);
        }

        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        *slot = Some(provider);
    });
}

#[cfg(test)]
mod tests {
    use super::{SHADOW_PAD, css};
    use crate::Material;
    use crate::settings::Settings;

    #[test]
    fn a_stylesheet_carries_the_palette_the_radius_and_the_font() {
        let settings = Settings {
            foreground: "#ebdbb2".to_owned(),
            background: "#1d2021".to_owned(),
            accent: "#83a598".to_owned(),
            border_color: Some("rgba(235, 219, 178, 0.2)".to_owned()),
            radius: 18,
            opacity: 0.9,
            font: Some("Iosevka".to_owned()),
            font_size: Some("11pt".to_owned()),
            key_hud_size: 32,
            ..Settings::default()
        };
        let css = css(&settings);

        assert!(css.contains("color: #ebdbb2;"), "{css}");
        assert!(
            css.contains("background-color: rgba(29, 32, 33, 0.900);"),
            "{css}"
        );
        assert!(
            css.contains("border: 1px solid rgba(235, 219, 178, 0.200);"),
            "{css}"
        );
        assert!(css.contains("border-radius: 18px;"), "{css}");
        assert!(css.contains("font-family: \"Iosevka\";"), "{css}");
        assert!(css.contains("font-size: 11pt;"), "{css}");
        assert!(css.contains("font-size: 32px;"), "{css}");
        // The accent paints the OSD bar and says which text stays readable on
        // a modifier key painted in it.
        assert!(
            css.contains("background-color: rgba(131, 165, 152, 0.900);"),
            "{css}"
        );
        assert!(css.contains("color: #000000;"), "{css}");
        // The rules the surfaces use are all there.
        for class in [
            "auga-lens-surface",
            "auga-lens-frame",
            "auga-lens-card",
            "auga-lens-osd",
            "auga-lens-osd-icon",
            "auga-lens-osd-media",
            "auga-lens-osd-bar",
            "auga-lens-osd-bar-fill",
            "auga-lens-osd-value",
            "auga-lens-osd-label",
            "auga-lens-keyhud",
            "auga-lens-key",
            "auga-lens-key-mod",
            "auga-lens-new",
        ] {
            assert!(css.contains(class), "{class} is missing:\n{css}");
        }
        // A plain card has no wash, no inner rim and no room for a shadow.
        assert!(!css.contains("linear-gradient"), "{css}");
        assert!(!css.contains("box-shadow: 0"), "{css}");
        assert!(css.contains("padding: 0px;"), "{css}");
    }

    #[test]
    fn frosted_glass_washes_the_card_and_lights_its_rim() {
        let settings = Settings {
            material: Material::Glass,
            background: "#181b22".to_owned(),
            ..Settings::default()
        };
        let css = css(&settings);

        assert!(
            css.contains("background-image: linear-gradient(180deg"),
            "{css}"
        );
        assert!(
            css.contains("inset 0 1px 0 rgba(255, 255, 255, 0.38)"),
            "{css}"
        );
        assert!(
            css.contains("inset 0 0 0 1px rgba(255, 255, 255, 0.04)"),
            "{css}"
        );
        // With no border colour chosen, the glass gets a brighter rim.
        assert!(
            css.contains("border: 1px solid rgba(255, 255, 255, 0.26);"),
            "{css}"
        );
        // The card's own colour is still the settings' one, at the opacity.
        assert!(
            css.contains("background-color: rgba(24, 27, 34, 0.940);"),
            "{css}"
        );
    }

    #[test]
    fn a_shadow_keeps_room_around_the_card_and_is_drawn_inside_it() {
        let plain = Settings {
            shadow: true,
            ..Settings::default()
        };
        let css_plain = css(&plain);

        assert!(
            css_plain.contains(&format!("padding: {SHADOW_PAD}px;")),
            "{css_plain}"
        );
        assert!(
            css_plain.contains("box-shadow: 0 8px 24px rgba(0, 0, 0, 0.30);"),
            "{css_plain}"
        );

        // Glass and shadow are one box-shadow list, not two declarations.
        let glass = Settings {
            material: Material::Glass,
            shadow: true,
            ..Settings::default()
        };
        let css_glass = css(&glass);

        assert!(
            css_glass.contains("box-shadow: 0 8px 24px rgba(0, 0, 0, 0.30), inset 0 1px 0"),
            "{css_glass}"
        );
        assert_eq!(css_glass.matches("box-shadow: 0").count(), 1, "{css_glass}");
    }

    #[test]
    fn the_border_width_is_the_pixels_the_card_keeps() {
        let none = css(&Settings {
            border_width: 0,
            ..Settings::default()
        });

        assert!(none.contains("border: none;"), "{none}");

        let thick = css(&Settings {
            border_width: 3,
            border_color: Some("#ffd166".to_owned()),
            ..Settings::default()
        });

        assert!(thick.contains("border: 3px solid #ffd166;"), "{thick}");
    }

    #[test]
    fn a_colour_carrying_an_alpha_multiplies_with_the_opacity() {
        let settings = Settings {
            background: "rgba(18, 24, 38, 0.72)".to_owned(),
            opacity: 0.8,
            ..Settings::default()
        };
        let generated = css(&settings);

        // 0.72 * 0.8 = 0.576
        assert!(
            generated.contains("background-color: rgba(18, 24, 38, 0.576);"),
            "{generated}"
        );

        // A hex colour with its own alpha is read the same way.
        let hex = css(&Settings {
            background: "#181b22cc".to_owned(),
            opacity: 0.5,
            ..Settings::default()
        });

        assert_eq!(
            hex.lines()
                .find(|line| line.contains("background-color: rgba(24")),
            Some("  background-color: rgba(24, 27, 34, 0.400);"),
            "{hex}"
        );

        // A colour this program cannot parse is left to GTK as written.
        let unknown = css(&Settings {
            background: "rebeccapurple".to_owned(),
            ..Settings::default()
        });

        assert!(
            unknown.contains("background-color: rebeccapurple;"),
            "{unknown}"
        );

        // `transparent` is a colour, and an alpha of zero.
        let transparent = css(&Settings {
            background: "transparent".to_owned(),
            ..Settings::default()
        });

        assert!(
            transparent.contains("background-color: rgba(0, 0, 0, 0.000);"),
            "{transparent}"
        );
    }

    #[test]
    fn a_stylesheet_of_your_own_is_appended_after_the_generated_one() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("style.css");

        std::fs::write(&path, ".auga-lens-osd { padding: 40px; }\n").expect("write");

        let settings = Settings {
            style_css: Some(path),
            ..Settings::default()
        };
        let css = css(&settings);

        let generated = css.find(".auga-lens-card").expect("the generated rules");
        let extra = css
            .find(".auga-lens-osd { padding: 40px; }")
            .expect("the stylesheet of your own");

        assert!(generated < extra, "the user's rules come last:\n{css}");
    }

    #[test]
    fn a_colour_a_settings_file_cannot_use_falls_back_to_the_default() {
        for bad in ["not a colour", "#gggggg", "rgb(1, 2)"] {
            let settings = Settings {
                background: bad.to_owned(),
                ..Settings::default()
            };
            let css = css(&settings);

            assert!(
                css.contains("background-color: rgba(24, 27, 34, 0.940);"),
                "{bad}: {css}"
            );
        }
    }
}
