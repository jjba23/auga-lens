// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The overlays a desktop reaches for while presenting.
//!
//! AugaLens is one program with four faces: a magnifying lens that follows the
//! pointer, a full-screen zoom, a colour picker with a magnified pixel grid,
//! and the cards the session draws on its own — a HUD for the keys being
//! pressed, and an OSD for the volume, the brightness and the track that is
//! playing.  It reads its own Scheme settings with libguile, and has no
//! dependency on a shell or a bar crate.

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "layer-shell")]
use gtk::prelude::*;
use gtk4 as gtk;

pub mod capture;
pub mod colour;
pub mod control;
#[cfg(feature = "guile")]
pub mod guile;
pub mod keyhud;
pub mod keys;
pub mod lens;
pub mod levels;
pub mod media;
pub mod osd;
pub mod settings;
pub mod stylesheet;
mod surface;

pub use settings::Settings;

/// The version this build reports, to `--version` and to `--print-config`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where on the output a card sits.  The four corners are anchored to two
/// edges; the two centred positions are anchored to one, which is how a layer
/// surface asks a compositor to centre it on the other axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    TopLeft,
    TopRight,
    TopCenter,
    BottomLeft,
    BottomRight,
    #[default]
    BottomCenter,
}

impl Position {
    /// The spellings a settings file may use.  A symbol and a string read the
    /// same way, because `'top-right` and `"top-right"` are one decision.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "top-left" | "top_left" | "topleft" => Some(Self::TopLeft),
            "top-right" | "top_right" | "topright" => Some(Self::TopRight),
            "top-center" | "top_center" | "topcenter" | "top-centre" | "top_centre" => {
                Some(Self::TopCenter)
            }
            "bottom-left" | "bottom_left" | "bottomleft" => Some(Self::BottomLeft),
            "bottom-right" | "bottom_right" | "bottomright" => Some(Self::BottomRight),
            "bottom-center" | "bottom_center" | "bottomcenter" | "bottom-centre"
            | "bottom_centre" => Some(Self::BottomCenter),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::TopCenter => "top-center",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
            Self::BottomCenter => "bottom-center",
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight | Self::TopCenter)
    }

    pub fn is_right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    /// Neither side anchored: the compositor centres the surface on the
    /// horizontal axis.
    pub fn is_centered(self) -> bool {
        matches!(self, Self::TopCenter | Self::BottomCenter)
    }
}

/// The outline of the lens: the circle a magnifying glass has always had, or
/// the square that shows a pixel grid without cutting its corners off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LensShape {
    #[default]
    Circle,
    Square,
}

impl LensShape {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "circle" | "round" | "ring" => Some(Self::Circle),
            "square" | "box" | "rect" => Some(Self::Square),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Square => "square",
        }
    }
}

/// How the picked colour is written: the format the clipboard and stdout get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColourFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
}

impl ColourFormat {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "hex" | "hexadecimal" => Some(Self::Hex),
            "rgb" => Some(Self::Rgb),
            "hsl" => Some(Self::Hsl),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hex => "hex",
            Self::Rgb => "rgb",
            Self::Hsl => "hsl",
        }
    }
}

/// What a card is made of.
///
/// `Plain` is one flat translucent colour.  `Glass` is the frosted card a
/// desktop draws: the same translucent base with a layered wash, a specular
/// line across the top and an inner rim, which is as far as a GTK surface can
/// go on its own — a real blur of what is behind it is a compositor's rule
/// (the README has the rules for niri, Hyprland and KWin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Material {
    #[default]
    Plain,
    Glass,
}

impl Material {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "plain" | "flat" | "solid" => Some(Self::Plain),
            "glass" | "frosted" | "frost" | "glassmorphism" => Some(Self::Glass),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Glass => "glass",
        }
    }

    pub fn is_glass(self) -> bool {
        matches!(self, Self::Glass)
    }
}

/// Which layer-shell layer a surface asks for.  A lens over a fullscreen slide
/// is `overlay`; a card that should stay under a bar is `top` or `bottom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceLayer {
    Background,
    Bottom,
    Top,
    #[default]
    Overlay,
}

impl SurfaceLayer {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "background" => Some(Self::Background),
            "bottom" => Some(Self::Bottom),
            "top" => Some(Self::Top),
            "overlay" => Some(Self::Overlay),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Overlay => "overlay",
        }
    }
}

/// The widget name a generated stylesheet and a compositor's layer rules both
/// key off (`auga-lens-osd`, `auga-lens-keyhud`, `auga-lens-magnifier`, ...).
pub fn widget_id(name: &str) -> String {
    format!("auga-lens-{name}")
}

/// Whether this display can carry a layer-shell surface.  A build without the
/// `layer-shell` feature always answers no, and the windows then fall back to
/// what the session's window manager does with an ordinary window.
#[cfg(feature = "layer-shell")]
pub fn layer_shell_available() -> bool {
    let Some(display) = gtk::gdk::Display::default() else {
        return false;
    };

    display.backend().is_wayland() && gtk4_layer_shell::is_supported()
}

#[cfg(not(feature = "layer-shell"))]
pub fn layer_shell_available() -> bool {
    false
}

/// Remove a GLib source by id.  A source that already fired is a no-op.
pub(crate) fn remove_source(source: gtk::glib::SourceId) {
    source.remove();
}

thread_local! {
    /// What a surface calls once it has nothing left on screen.  The program
    /// installs it so a one-shot invocation (`auga-lens --osd volume 40`,
    /// `auga-lens --pick`) exits when its card is gone, while the resident daemon
    /// keeps running.
    static IDLE_HOOK: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn set_idle_hook(hook: impl Fn() + 'static) {
    IDLE_HOOK.with(|slot| *slot.borrow_mut() = Some(Rc::new(hook)));
}

/// Ask for `hook` to be called whenever the display's monitors change: an
/// output connected or gone, or its geometry, scale or configuration changed.
///
/// The interactive overlay asks for a fresh capture on its own when this
/// happens, so a hook only has to deal with the cards it owns.  Register it
/// once, on the thread that owns GTK.
pub fn on_monitors_changed(hook: impl Fn() + 'static) {
    surface::watch_monitors(move || {
        hook();
        crate::lens::monitors_changed();
    });
}

/// Hand `callback` to the main loop from any thread.
///
/// [`gtk::glib::MainContext::invoke`] may run its closure directly when the
/// main context has no owner — before the loop starts iterating, or between
/// two of its turns — which would run GTK on the thread that called it.  An
/// idle source always waits for the loop's own thread, so a key event read on
/// a reader thread and a volume read on the watcher thread reach the surfaces
/// from the one thread that may touch them.
pub fn on_main_thread(callback: impl FnOnce() + Send + 'static) {
    let _ = gtk::glib::idle_add_once(callback);
}

/// Tell the program a surface has finished.  Called from the main thread only.
pub(crate) fn idle() {
    let hook = IDLE_HOOK.with(|slot| slot.borrow().clone());

    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(test)]
mod tests {
    use super::{ColourFormat, LensShape, Material, Position, SurfaceLayer};

    #[test]
    fn a_position_reads_from_a_symbol_or_a_string() {
        for (text, expected) in [
            ("top-left", Position::TopLeft),
            ("top-right", Position::TopRight),
            ("top-center", Position::TopCenter),
            ("bottom-left", Position::BottomLeft),
            ("bottom-right", Position::BottomRight),
            ("bottom-center", Position::BottomCenter),
        ] {
            assert_eq!(Position::parse(text), Some(expected));
            assert_eq!(expected.name(), text);
        }

        assert_eq!(Position::parse("middle"), None);
        assert_eq!(Position::parse("top_centre"), Some(Position::TopCenter));
    }

    #[test]
    fn a_position_says_which_edges_it_anchors() {
        assert!(Position::TopCenter.is_top());
        assert!(Position::TopCenter.is_centered());
        assert!(!Position::TopCenter.is_left());
        assert!(!Position::TopCenter.is_right());
        assert!(Position::BottomLeft.is_left());
        assert!(!Position::BottomLeft.is_centered());
        assert_eq!(Position::default(), Position::BottomCenter);
    }

    #[test]
    fn the_names_a_settings_file_writes_are_the_ones_this_program_prints() {
        for (text, expected) in [("circle", LensShape::Circle), ("square", LensShape::Square)] {
            assert_eq!(LensShape::parse(text), Some(expected));
            assert_eq!(expected.name(), text);
        }

        for (text, expected) in [
            ("hex", ColourFormat::Hex),
            ("rgb", ColourFormat::Rgb),
            ("hsl", ColourFormat::Hsl),
        ] {
            assert_eq!(ColourFormat::parse(text), Some(expected));
            assert_eq!(expected.name(), text);
        }

        for (text, expected) in [
            ("background", SurfaceLayer::Background),
            ("bottom", SurfaceLayer::Bottom),
            ("top", SurfaceLayer::Top),
            ("overlay", SurfaceLayer::Overlay),
        ] {
            assert_eq!(SurfaceLayer::parse(text), Some(expected));
            assert_eq!(expected.name(), text);
        }

        for (text, expected) in [("plain", Material::Plain), ("glass", Material::Glass)] {
            assert_eq!(Material::parse(text), Some(expected));
            assert_eq!(expected.name(), text);
        }

        assert_eq!(Material::parse("frosted"), Some(Material::Glass));
        assert_eq!(Material::parse("marble"), None);
        assert_eq!(ColourFormat::parse("cmyk"), None);
        assert_eq!(SurfaceLayer::parse("below"), None);
    }
}
