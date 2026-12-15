// auga -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The stylesheet every auga surface wears.
//!
//! A palette described in Scheme becomes CSS once: the OSD card, the key HUD
//! and the lens readout are GTK widgets, so the colours, the radius, the
//! opacity and the font a settings file names are a stylesheet rather than a
//! paint call.  A stylesheet of the user's own (`#:style-css`) is appended
//! after it, so the generated rules are a starting point and never the last
//! word.

use std::cell::RefCell;

use gtk::gdk;
use gtk4 as gtk;

use crate::colour::Colour;
use crate::settings::Settings;

thread_local! {
    /// The provider this process installed.  A reload replaces it, because
    /// two providers on one display would both still be applied.
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

fn colour_or(text: &str, fallback: Colour) -> Colour {
    Colour::parse(text).unwrap_or(fallback)
}

/// The CSS a settings file describes.
pub fn css(settings: &Settings) -> String {
    let foreground = colour_or(&settings.foreground, Colour::new(242, 240, 235));
    let background = colour_or(&settings.background, Colour::new(24, 27, 34));
    let accent = colour_or(&settings.accent, Colour::new(122, 162, 247));
    let border = settings
        .border_color
        .as_deref()
        .and_then(Colour::parse)
        .map(|colour| colour.rgba(0.4))
        .unwrap_or_else(|| "rgba(255, 255, 255, 0.12)".to_owned());
    let card = background.rgba(settings.opacity);
    // The palette names may be CSS colours this program does not parse; a
    // colour it *can* parse is written back as the hex it resolves to, and one
    // it cannot is left as the settings file wrote it.
    let foreground_css = if Colour::parse(&settings.foreground).is_some() {
        foreground.hex()
    } else {
        settings.foreground.clone()
    };
    let accent_css = accent.hex();
    let radius = settings.radius.max(0);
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

    let mut css = format!(
        "/* auga -- generated from the settings file */\n\
         window.auga-surface {{\n\
           background-color: transparent;\n\
           background-image: none;\n\
           box-shadow: none;\n\
         }}\n\
         .auga-card {{\n\
           background-color: {card};\n\
           color: {foreground_css};\n\
           border: 1px solid {border};\n\
           border-radius: {radius}px;\n\
           {font}\n\
           {font_size}\n\
         }}\n\
         .auga-osd {{\n\
           padding: 16px 18px;\n\
         }}\n\
         .auga-osd-icon {{\n\
           color: {foreground_css};\n\
           opacity: 0.92;\n\
         }}\n\
         .auga-osd-monogram {{\n\
           color: {foreground_css};\n\
           font-weight: 700;\n\
         }}\n\
         .auga-osd-value {{\n\
           font-size: 150%;\n\
           font-weight: 700;\n\
         }}\n\
         .auga-osd-bar {{\n\
           background-color: {track};\n\
           border-radius: 999px;\n\
           min-height: 6px;\n\
         }}\n\
         .auga-osd-bar-fill {{\n\
           background-color: {accent_css};\n\
           border-radius: 999px;\n\
           min-height: 6px;\n\
         }}\n\
         .auga-osd-label {{\n\
           font-size: 85%;\n\
           opacity: 0.72;\n\
         }}\n\
         .auga-osd-detail {{\n\
           font-size: 80%;\n\
           opacity: 0.55;\n\
         }}\n\
         .auga-keyhud {{\n\
           padding: 10px 14px;\n\
         }}\n\
         .auga-key {{\n\
           background-color: {key_background};\n\
           color: {foreground_css};\n\
           border: 1px solid {border};\n\
           border-radius: {key_radius}px;\n\
           padding: 4px 12px;\n\
           font-size: {key_size}px;\n\
           font-weight: 700;\n\
           {font}\n\
         }}\n\
         .auga-key-mod {{\n\
           background-color: {accent_card};\n\
           color: {accent_text};\n\
           border-color: transparent;\n\
         }}\n\
         @keyframes auga-fade-in {{\n\
           from {{ opacity: 0; }}\n\
           to {{ opacity: 1; }}\n\
         }}\n\
         .auga-new {{\n\
           animation: auga-fade-in 140ms ease-out;\n\
         }}\n",
        track = "rgba(255, 255, 255, 0.16)",
        key_background = "rgba(255, 255, 255, 0.10)",
        key_radius = (radius - 4).max(0),
        key_size = settings.key_hud_size,
        accent_card = accent.rgba(0.9),
        accent_text = accent.contrast().hex(),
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
    use super::css;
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
            "auga-surface",
            "auga-card",
            "auga-osd",
            "auga-osd-icon",
            "auga-osd-bar",
            "auga-osd-bar-fill",
            "auga-osd-value",
            "auga-osd-label",
            "auga-keyhud",
            "auga-key",
            "auga-key-mod",
            "auga-new",
        ] {
            assert!(css.contains(class), "{class} is missing:\n{css}");
        }
    }

    #[test]
    fn a_stylesheet_of_your_own_is_appended_after_the_generated_one() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("style.css");

        std::fs::write(&path, ".auga-osd { padding: 40px; }\n").expect("write");

        let settings = Settings {
            style_css: Some(path),
            ..Settings::default()
        };
        let css = css(&settings);

        let generated = css.find(".auga-card").expect("the generated rules");
        let extra = css
            .find(".auga-osd { padding: 40px; }")
            .expect("the stylesheet of your own");

        assert!(generated < extra, "the user's rules come last:\n{css}");
    }

    #[test]
    fn a_colour_a_settings_file_cannot_use_falls_back_to_the_default() {
        let settings = Settings {
            background: "not a colour".to_owned(),
            ..Settings::default()
        };
        let css = css(&settings);

        assert!(css.contains("rgba(24, 27, 34, 0.940)"), "{css}");
    }
}
