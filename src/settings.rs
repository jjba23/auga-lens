// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! AugaLens's settings: a Scheme file read by this program.
//!
//! libguile evaluates `$XDG_CONFIG_HOME/auga-lens/settings.scm` (or `--config
//! PATH`), `(auga-lens config)` builds the alist and [`from_alist`] turns it into
//! the program's own [`Settings`].  A missing settings file is not an error:
//! a program with nothing configured runs on its defaults.  A file that raises
//! is reported and the program keeps what it had, exactly as a value the reader
//! cannot use leaves that setting at its default.

use std::path::{Path, PathBuf};

use crate::{ColourFormat, LensShape, Material, Position, SurfaceLayer, VERSION};

/// The smallest and largest lens a settings file may ask for, in pixels.
pub const MIN_LENS_SIZE: i32 = 120;
pub const MAX_LENS_SIZE: i32 = 1600;
/// How much a lens magnifies, at its weakest and strongest.
pub const MIN_LENS_ZOOM: f64 = 1.25;
pub const MAX_LENS_ZOOM: f64 = 32.0;
/// The full-screen zoom's own limits.
pub const MIN_ZOOM_FACTOR: f64 = 1.0;
pub const MAX_ZOOM_FACTOR: f64 = 32.0;

/// One AugaLens configuration, already normalized to the values the program
/// accepts.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    // The palette and material of every surface.
    pub foreground: String,
    pub background: String,
    pub accent: String,
    pub border_color: Option<String>,
    pub border_width: i32,
    pub radius: i32,
    pub opacity: f64,
    /// The card's material: a flat colour or frosted glass.
    pub material: Material,
    /// Whether a card keeps room for (and draws) a soft drop shadow.
    pub shadow: bool,
    pub font: Option<String>,
    pub font_size: Option<String>,
    /// A stylesheet of your own, appended to the generated one.
    pub style_css: Option<PathBuf>,
    // Where a surface sits.
    pub layer: SurfaceLayer,
    /// A connector name (`eDP-1`); unset follows the compositor.
    pub output: Option<String>,
    pub margin: i32,
    pub top_margin: i32,
    // The lens the pointer drags around.
    pub lens_size: i32,
    pub lens_zoom: f64,
    pub lens_shape: LensShape,
    pub lens_border: f64,
    pub lens_dim: f64,
    pub lens_crosshair: bool,
    // Full-screen zoom.
    pub zoom_factor: f64,
    pub zoom_min: f64,
    pub zoom_max: f64,
    pub zoom_step: f64,
    // The colour picker.
    pub picker_zoom: f64,
    pub picker_grid: bool,
    pub picker_format: ColourFormat,
    // The key HUD.
    pub key_hud: bool,
    pub key_hud_position: Position,
    pub key_hud_size: i32,
    pub key_hud_timeout: i32,
    // The volume and brightness OSD.
    pub osd: bool,
    pub osd_position: Position,
    pub osd_size: i32,
    pub osd_timeout: i32,
    pub watch_brightness: bool,
    pub watch_volume: bool,
    /// Follow the session's MPRIS player, and draw a card when the track or
    /// the play state changes.
    pub watch_media: bool,
    /// The player to follow (`"spotify"`); unset follows whichever one plays.
    pub media_player: Option<String>,
    /// The input devices the key HUD reads; empty reads every readable
    /// `/dev/input/event*`.
    pub input_devices: Vec<PathBuf>,
    // The two external programs a session may name.
    pub capture_command: Option<String>,
    pub copy_command: Option<String>,
    /// What the reader could not use, reported once when the file is read.
    pub warnings: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            foreground: "#f2f0eb".to_owned(),
            background: "#181b22".to_owned(),
            accent: "#7aa2f7".to_owned(),
            border_color: None,
            border_width: 1,
            radius: 16,
            opacity: 0.94,
            material: Material::Plain,
            shadow: false,
            font: None,
            font_size: None,
            style_css: None,
            layer: SurfaceLayer::Overlay,
            output: None,
            margin: 12,
            top_margin: 12,
            lens_size: 220,
            lens_zoom: 2.5,
            lens_shape: LensShape::Circle,
            lens_border: 3.0,
            lens_dim: 0.35,
            lens_crosshair: true,
            zoom_factor: 2.0,
            zoom_min: 1.25,
            zoom_max: 8.0,
            zoom_step: 0.5,
            picker_zoom: 12.0,
            picker_grid: true,
            picker_format: ColourFormat::Hex,
            key_hud: true,
            key_hud_position: Position::BottomRight,
            key_hud_size: 28,
            key_hud_timeout: 1600,
            osd: true,
            osd_position: Position::BottomCenter,
            osd_size: 240,
            osd_timeout: 1400,
            watch_brightness: true,
            watch_volume: true,
            watch_media: true,
            media_player: None,
            input_devices: Vec::new(),
            capture_command: None,
            copy_command: None,
            warnings: Vec::new(),
        }
    }
}

impl Settings {
    /// Keep every number inside what can actually be drawn, so a settings file
    /// and a command-line flag cannot disagree about what the program accepts.
    pub fn clamped(mut self) -> Self {
        self.radius = self.radius.clamp(0, 64);
        self.border_width = self.border_width.clamp(0, 8);
        self.opacity = self.opacity.clamp(0.0, 1.0);
        self.margin = self.margin.clamp(0, 200);
        self.top_margin = self.top_margin.clamp(0, 200);
        self.lens_size = self.lens_size.clamp(MIN_LENS_SIZE, MAX_LENS_SIZE);
        self.lens_zoom = self.lens_zoom.clamp(MIN_LENS_ZOOM, MAX_LENS_ZOOM);
        self.lens_border = self.lens_border.clamp(0.0, 24.0);
        self.lens_dim = self.lens_dim.clamp(0.0, 0.9);
        self.zoom_min = self.zoom_min.clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR);
        self.zoom_max = self.zoom_max.clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR);

        if self.zoom_min > self.zoom_max {
            std::mem::swap(&mut self.zoom_min, &mut self.zoom_max);
        }

        self.zoom_factor = self.zoom_factor.clamp(self.zoom_min, self.zoom_max);
        self.zoom_step = self.zoom_step.clamp(0.05, 4.0);
        self.picker_zoom = self.picker_zoom.clamp(2.0, 64.0);
        self.key_hud_size = self.key_hud_size.clamp(10, 96);
        self.key_hud_timeout = self.key_hud_timeout.clamp(200, 10_000);
        self.osd_size = self.osd_size.clamp(120, 640);
        self.osd_timeout = self.osd_timeout.clamp(200, 10_000);

        self
    }

    /// A `#:style-css` written relative to the settings file is relative to
    /// the settings file, not to the directory AugaLens was started in.
    pub fn resolve_style_css(&mut self, config: &Path) {
        if let Some(path) = self.style_css.clone()
            && path.is_relative()
        {
            self.style_css = Some(
                config
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
                    .join(path),
            );
        }
    }

    /// Replace the stylesheet with the one a `--style-css` flag named, so it
    /// keeps beating the configured one.
    pub fn set_style_css(&mut self, path: PathBuf) {
        self.style_css = Some(path);
    }

    /// The settings as `--print-config` writes them: one key per line, in the
    /// order a settings file would read them, with `-` for "unset".
    pub fn render(&self, config: &Path) -> String {
        let show = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
        let path = |value: &Option<PathBuf>| {
            value
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "-".to_owned())
        };
        let flag = |value: bool| if value { "true" } else { "false" };

        format!(
            "auga-lens {VERSION} settings\n\
             config: {config}\n\
             style-css: {style_css}\n\
             foreground: {foreground}\n\
             background: {background}\n\
             accent: {accent}\n\
             border-color: {border_color}\n\
             border-width: {border_width}\n\
             radius: {radius}\n\
             opacity: {opacity}\n\
             material: {material}\n\
             shadow: {shadow}\n\
             font: {font}\n\
             font-size: {font_size}\n\
             layer: {layer}\n\
             output: {output}\n\
             margin: {margin}\n\
             top-margin: {top_margin}\n\
             lens-size: {lens_size}\n\
             lens-zoom: {lens_zoom}\n\
             lens-shape: {lens_shape}\n\
             lens-border: {lens_border}\n\
             lens-dim: {lens_dim}\n\
             lens-crosshair: {lens_crosshair}\n\
             zoom-factor: {zoom_factor}\n\
             zoom-min: {zoom_min}\n\
             zoom-max: {zoom_max}\n\
             zoom-step: {zoom_step}\n\
             picker-zoom: {picker_zoom}\n\
             picker-grid: {picker_grid}\n\
             picker-format: {picker_format}\n\
             key-hud: {key_hud}\n\
             key-hud-position: {key_hud_position}\n\
             key-hud-size: {key_hud_size}\n\
             key-hud-timeout: {key_hud_timeout}\n\
             osd: {osd}\n\
             osd-position: {osd_position}\n\
             osd-size: {osd_size}\n\
             osd-timeout: {osd_timeout}\n\
             watch-brightness: {watch_brightness}\n\
             watch-volume: {watch_volume}\n\
             watch-media: {watch_media}\n\
             media-player: {media_player}\n\
             input-devices: {input_devices}\n\
             capture-command: {capture_command}\n\
             copy-command: {copy_command}\n",
            config = config.display(),
            style_css = path(&self.style_css),
            foreground = self.foreground,
            background = self.background,
            accent = self.accent,
            border_color = show(&self.border_color),
            border_width = self.border_width,
            radius = self.radius,
            opacity = self.opacity,
            material = self.material.name(),
            shadow = flag(self.shadow),
            font = show(&self.font),
            font_size = show(&self.font_size),
            layer = self.layer.name(),
            output = show(&self.output),
            margin = self.margin,
            top_margin = self.top_margin,
            lens_size = self.lens_size,
            lens_zoom = self.lens_zoom,
            lens_shape = self.lens_shape.name(),
            lens_border = self.lens_border,
            lens_dim = self.lens_dim,
            lens_crosshair = flag(self.lens_crosshair),
            zoom_factor = self.zoom_factor,
            zoom_min = self.zoom_min,
            zoom_max = self.zoom_max,
            zoom_step = self.zoom_step,
            picker_zoom = self.picker_zoom,
            picker_grid = flag(self.picker_grid),
            picker_format = self.picker_format.name(),
            key_hud = flag(self.key_hud),
            key_hud_position = self.key_hud_position.name(),
            key_hud_size = self.key_hud_size,
            key_hud_timeout = self.key_hud_timeout,
            osd = flag(self.osd),
            osd_position = self.osd_position.name(),
            osd_size = self.osd_size,
            osd_timeout = self.osd_timeout,
            watch_brightness = flag(self.watch_brightness),
            watch_volume = flag(self.watch_volume),
            watch_media = flag(self.watch_media),
            media_player = show(&self.media_player),
            input_devices = if self.input_devices.is_empty() {
                "-".to_owned()
            } else {
                self.input_devices
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            capture_command = show(&self.capture_command),
            copy_command = show(&self.copy_command),
        )
    }
}

// ---------------------------------------------------------------------------
// Reading the alist `(auga-lens config)` produces
// ---------------------------------------------------------------------------

/// One `(auga-lens config)` alist as the program's own settings.
///
/// A key this build does not know is ignored: a settings file is a place to
/// add a key before the program learns it, not a contract that stops it.  The
/// Scheme module checks the names and types it knows, where a typo can be
/// reported with the list of names that would have worked; a shape the module
/// could not have written leaves that setting alone.
#[cfg(feature = "guile")]
pub fn from_alist(entries: &[(String, crate::guile::SchemeValue)]) -> Settings {
    let mut settings = Settings::default();

    for (key, value) in entries {
        match key.as_str() {
            "style-css" => settings.style_css = text(value).map(PathBuf::from),
            "foreground" => {
                if let Some(colour) = text(value) {
                    settings.foreground = colour;
                }
            }
            "background" => {
                if let Some(colour) = text(value) {
                    settings.background = colour;
                }
            }
            "accent" => {
                if let Some(colour) = text(value) {
                    settings.accent = colour;
                }
            }
            "border-color" => settings.border_color = text(value),
            "border-width" => {
                if let Some(number) = integer(value) {
                    settings.border_width = number;
                }
            }
            "material" => {
                if let Some(material) = text(value).as_deref().and_then(Material::parse) {
                    settings.material = material;
                }
            }
            "shadow?" => {
                if let Some(enabled) = flag(value) {
                    settings.shadow = enabled;
                }
            }
            "radius" => {
                if let Some(number) = integer(value) {
                    settings.radius = number;
                }
            }
            "opacity" => {
                if let Some(number) = number(value) {
                    settings.opacity = number;
                }
            }
            "font" => settings.font = text(value),
            "font-size" => settings.font_size = text(value),
            "layer" => {
                if let Some(layer) = text(value).as_deref().and_then(SurfaceLayer::parse) {
                    settings.layer = layer;
                }
            }
            "output" => settings.output = text(value),
            "margin" => {
                if let Some(number) = integer(value) {
                    settings.margin = number;
                }
            }
            "top-margin" => {
                if let Some(number) = integer(value) {
                    settings.top_margin = number;
                }
            }
            "lens-size" => {
                if let Some(number) = integer(value) {
                    settings.lens_size = number;
                }
            }
            "lens-zoom" => {
                if let Some(number) = number(value) {
                    settings.lens_zoom = number;
                }
            }
            "lens-shape" => {
                if let Some(shape) = text(value).as_deref().and_then(LensShape::parse) {
                    settings.lens_shape = shape;
                }
            }
            "lens-border" => {
                if let Some(number) = number(value) {
                    settings.lens_border = number;
                }
            }
            "lens-dim" => {
                if let Some(number) = number(value) {
                    settings.lens_dim = number;
                }
            }
            "lens-crosshair?" => {
                if let Some(enabled) = flag(value) {
                    settings.lens_crosshair = enabled;
                }
            }
            "zoom-factor" => {
                if let Some(number) = number(value) {
                    settings.zoom_factor = number;
                }
            }
            "zoom-min" => {
                if let Some(number) = number(value) {
                    settings.zoom_min = number;
                }
            }
            "zoom-max" => {
                if let Some(number) = number(value) {
                    settings.zoom_max = number;
                }
            }
            "zoom-step" => {
                if let Some(number) = number(value) {
                    settings.zoom_step = number;
                }
            }
            "picker-zoom" => {
                if let Some(number) = number(value) {
                    settings.picker_zoom = number;
                }
            }
            "picker-grid?" => {
                if let Some(enabled) = flag(value) {
                    settings.picker_grid = enabled;
                }
            }
            "picker-format" => {
                if let Some(format) = text(value).as_deref().and_then(ColourFormat::parse) {
                    settings.picker_format = format;
                }
            }
            "key-hud?" => {
                if let Some(enabled) = flag(value) {
                    settings.key_hud = enabled;
                }
            }
            "key-hud-position" => {
                if let Some(position) = text(value).as_deref().and_then(Position::parse) {
                    settings.key_hud_position = position;
                }
            }
            "key-hud-size" => {
                if let Some(number) = integer(value) {
                    settings.key_hud_size = number;
                }
            }
            "key-hud-timeout" => {
                if let Some(number) = integer(value) {
                    settings.key_hud_timeout = number;
                }
            }
            "osd?" => {
                if let Some(enabled) = flag(value) {
                    settings.osd = enabled;
                }
            }
            "osd-position" => {
                if let Some(position) = text(value).as_deref().and_then(Position::parse) {
                    settings.osd_position = position;
                }
            }
            "osd-size" => {
                if let Some(number) = integer(value) {
                    settings.osd_size = number;
                }
            }
            "osd-timeout" => {
                if let Some(number) = integer(value) {
                    settings.osd_timeout = number;
                }
            }
            "watch-brightness?" => {
                if let Some(enabled) = flag(value) {
                    settings.watch_brightness = enabled;
                }
            }
            "watch-volume?" => {
                if let Some(enabled) = flag(value) {
                    settings.watch_volume = enabled;
                }
            }
            "watch-media?" => {
                if let Some(enabled) = flag(value) {
                    settings.watch_media = enabled;
                }
            }
            "media-player" => settings.media_player = text(value),
            "input-devices" => settings.input_devices = path_list(value),
            "capture-command" => settings.capture_command = text(value),
            "copy-command" => settings.copy_command = text(value),
            _ => {}
        }
    }

    settings.clamped()
}

/// `#:input-devices` is one path or a list of paths; nothing named is every
/// readable device.
#[cfg(feature = "guile")]
fn path_list(value: &crate::guile::SchemeValue) -> Vec<PathBuf> {
    use crate::guile::SchemeValue;

    match value {
        SchemeValue::List(items) => items.iter().filter_map(text).map(PathBuf::from).collect(),
        single => text(single).map(PathBuf::from).into_iter().collect(),
    }
}

#[cfg(feature = "guile")]
fn flag(value: &crate::guile::SchemeValue) -> Option<bool> {
    match value {
        crate::guile::SchemeValue::Bool(flag) => Some(*flag),
        _ => None,
    }
}

/// A string or a symbol, which is how a language writes a name: `'cover` and
/// `"cover"` are one value.
#[cfg(feature = "guile")]
fn text(value: &crate::guile::SchemeValue) -> Option<String> {
    match value {
        crate::guile::SchemeValue::Text(text) | crate::guile::SchemeValue::Symbol(text) => {
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        }
        _ => None,
    }
}

#[cfg(feature = "guile")]
fn number(value: &crate::guile::SchemeValue) -> Option<f64> {
    match value {
        crate::guile::SchemeValue::Integer(number) => Some((*number).max(0) as f64),
        crate::guile::SchemeValue::Number(number) if number.is_finite() && *number >= 0.0 => {
            Some(*number)
        }
        _ => None,
    }
}

#[cfg(feature = "guile")]
fn integer(value: &crate::guile::SchemeValue) -> Option<i32> {
    match value {
        crate::guile::SchemeValue::Integer(number) => {
            Some((*number).clamp(0, i64::from(i32::MAX)) as i32)
        }
        crate::guile::SchemeValue::Number(number) if number.is_finite() => {
            Some(number.clamp(0.0, f64::from(i32::MAX)) as i32)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The runtime
// ---------------------------------------------------------------------------

/// A build without the settings language runs on the built-in defaults, and
/// says so when a file the user asked for is there.
#[cfg(not(feature = "guile"))]
pub fn install() -> Result<(), String> {
    Ok(())
}

#[cfg(not(feature = "guile"))]
pub fn load(config: &Path) -> Result<Settings, String> {
    let mut settings = Settings::default();

    if config.is_file() {
        settings.warnings.push(format!(
            "{} was not read: this build has no Guile, so the built-in defaults are in force",
            config.display()
        ));
    }

    Ok(settings)
}

/// Guile is global and thread-affine, so the process keeps exactly one runtime
/// and reuses it: every reload evaluates into the same interpreter.
#[cfg(feature = "guile")]
enum Slot {
    Unstarted,
    Ready(crate::guile::Guile),
    Failed(String),
}

#[cfg(feature = "guile")]
thread_local! {
    static RUNTIME: std::cell::RefCell<Slot> = const { std::cell::RefCell::new(Slot::Unstarted) };
}

/// Start Guile once, with `(auga-lens config)` on its load path.  Later calls are
/// no-ops, including the failed one: a runtime that did not start is not worth
/// starting twice.
#[cfg(feature = "guile")]
pub fn install() -> Result<(), String> {
    RUNTIME.with(|slot| {
        let mut slot = slot.borrow_mut();

        if matches!(*slot, Slot::Unstarted) {
            *slot = match crate::guile::Guile::init(&scheme_paths()) {
                Ok(guile) => Slot::Ready(guile),
                Err(error) => Slot::Failed(format!("could not start Guile: {error}")),
            };
        }

        match &*slot {
            Slot::Ready(_) => Ok(()),
            Slot::Failed(message) => Err(message.clone()),
            Slot::Unstarted => Err("Guile was not started".to_owned()),
        }
    })
}

/// Read `config` and return the settings it describes.
///
/// A file that does not exist is the defaults, not a failure.  A file that
/// raises, or that answers something other than an alist, is a failure the
/// caller reports while it keeps whatever it was using.
#[cfg(feature = "guile")]
pub fn load(config: &Path) -> Result<Settings, String> {
    if !config.is_file() {
        return Ok(Settings::default());
    }

    install()?;

    RUNTIME.with(|slot| {
        let slot = slot.borrow();
        let Slot::Ready(guile) = &*slot else {
            return Err("Guile is not running".to_owned());
        };

        // Every read starts from the defaults, so a file that no longer calls
        // `(auga-lens!)` cannot keep the settings the previous save asked for.
        let _ = guile.reset_settings();

        guile
            .load(config)
            .map_err(|error| format!("could not read {}: {error}", config.display()))?;

        let value = guile.settings().map_err(|error| {
            format!(
                "could not read the settings {} describe: {error}",
                config.display()
            )
        })?;

        let entries = match value {
            crate::guile::SchemeValue::Alist(entries) => entries,
            crate::guile::SchemeValue::List(items) if items.is_empty() => Vec::new(),
            other => {
                return Err(format!(
                    "(auga-lens-settings) answered {} instead of an alist",
                    other.kind()
                ));
            }
        };

        let mut settings = from_alist(&entries);

        settings.resolve_style_css(config);

        Ok(settings)
    })
}

/// The settings file the program reads when no path is given.
pub fn default_config_path() -> PathBuf {
    config_directory().join("auga-lens/settings.scm")
}

/// `$XDG_CONFIG_HOME`, or `~/.config` when it is unset.
pub fn config_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(directory);
    }

    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home).join(".config");
    }

    PathBuf::from(".")
}

/// The directories `(auga-lens config)` may live in, most specific first.
///
/// Only paths the user or the installer chose: a packaged program must not
/// load whatever happens to sit beside the caller, so the working directory is
/// never a candidate.
#[cfg(feature = "guile")]
pub fn scheme_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(directory) =
        std::env::var_os("AUGA_LENS_SCHEME_DIR").filter(|value| !value.is_empty())
    {
        candidates.push(PathBuf::from(directory));
    }

    if let Ok(executable) = std::env::current_exe()
        && let Some(bin) = executable.parent()
        && let Some(prefix) = bin.parent()
    {
        candidates.push(prefix.join("share/guile/site/3.0"));
    }

    // A development build finds the checkout's own Scheme, which is where the
    // language is written; a packaged build never has this path.
    #[cfg(debug_assertions)]
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scheme"));

    candidates.push(PathBuf::from("/usr/share/guile/site/3.0"));

    let mut paths = Vec::new();

    for candidate in candidates {
        let directory = std::fs::canonicalize(&candidate).unwrap_or(candidate);

        if directory.is_dir() && !paths.contains(&directory) {
            paths.push(directory);
        }
    }

    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_config_path_is_under_the_config_directory() {
        let path = default_config_path();

        assert!(path.ends_with("auga-lens/settings.scm"));
    }

    #[test]
    fn the_defaults_are_todays_behaviour() {
        let settings = Settings::default();

        assert_eq!(settings.foreground, "#f2f0eb");
        assert_eq!(settings.background, "#181b22");
        assert_eq!(settings.accent, "#7aa2f7");
        assert_eq!(settings.border_color, None);
        assert_eq!(settings.border_width, 1);
        assert_eq!(settings.radius, 16);
        assert_eq!(settings.opacity, 0.94);
        assert_eq!(settings.material, Material::Plain);
        assert!(!settings.shadow);
        assert_eq!(settings.style_css, None);
        assert_eq!(settings.layer, SurfaceLayer::Overlay);
        assert_eq!(settings.output, None);
        assert_eq!(settings.margin, 12);
        assert_eq!(settings.lens_size, 220);
        assert_eq!(settings.lens_zoom, 2.5);
        assert_eq!(settings.lens_shape, LensShape::Circle);
        assert_eq!(settings.lens_border, 3.0);
        assert_eq!(settings.lens_dim, 0.35);
        assert!(settings.lens_crosshair);
        assert_eq!(settings.zoom_factor, 2.0);
        assert_eq!(settings.zoom_min, 1.25);
        assert_eq!(settings.zoom_max, 8.0);
        assert_eq!(settings.zoom_step, 0.5);
        assert_eq!(settings.picker_zoom, 12.0);
        assert!(settings.picker_grid);
        assert_eq!(settings.picker_format, ColourFormat::Hex);
        assert!(settings.key_hud);
        assert_eq!(settings.key_hud_position, Position::BottomRight);
        assert_eq!(settings.key_hud_size, 28);
        assert_eq!(settings.key_hud_timeout, 1600);
        assert!(settings.osd);
        assert_eq!(settings.osd_position, Position::BottomCenter);
        assert_eq!(settings.osd_size, 240);
        assert_eq!(settings.osd_timeout, 1400);
        assert!(settings.watch_brightness);
        assert!(settings.watch_volume);
        assert_eq!(settings.capture_command, None);
        assert_eq!(settings.copy_command, None);
        assert!(settings.warnings.is_empty());
    }

    #[test]
    fn the_bounds_are_the_engines_own() {
        let settings = Settings {
            radius: 400,
            border_width: 99,
            opacity: 4.0,
            lens_size: 10,
            lens_zoom: 100.0,
            lens_dim: 1.0,
            zoom_min: 30.0,
            zoom_max: 1.0,
            zoom_factor: 100.0,
            picker_zoom: 1.0,
            key_hud_size: 2,
            key_hud_timeout: 5,
            osd_size: 10,
            osd_timeout: 100_000,
            ..Settings::default()
        }
        .clamped();

        assert_eq!(settings.radius, 64);
        assert_eq!(settings.border_width, 8);
        assert_eq!(settings.opacity, 1.0);
        assert_eq!(settings.lens_size, MIN_LENS_SIZE);
        assert_eq!(settings.lens_zoom, MAX_LENS_ZOOM);
        assert_eq!(settings.lens_dim, 0.9);
        // The two ends are put back in order before the factor is clamped.
        assert!(settings.zoom_min <= settings.zoom_max);
        assert!(settings.zoom_factor <= MAX_ZOOM_FACTOR);
        assert_eq!(settings.picker_zoom, 2.0);
        assert_eq!(settings.key_hud_size, 10);
        assert_eq!(settings.key_hud_timeout, 200);
        assert_eq!(settings.osd_size, 120);
        assert_eq!(settings.osd_timeout, 10_000);
    }

    #[test]
    fn a_stylesheet_written_beside_the_settings_file_is_found_beside_it() {
        let mut settings = Settings {
            style_css: Some(PathBuf::from("style.css")),
            ..Settings::default()
        };

        settings.resolve_style_css(Path::new("/home/somebody/.config/auga-lens/settings.scm"));

        assert_eq!(
            settings.style_css,
            Some(PathBuf::from("/home/somebody/.config/auga-lens/style.css"))
        );

        // An absolute path is left where it points.
        let mut settings = Settings {
            style_css: Some(PathBuf::from("/etc/auga-lens/style.css")),
            ..Settings::default()
        };

        settings.resolve_style_css(Path::new("/anywhere/settings.scm"));

        assert_eq!(
            settings.style_css,
            Some(PathBuf::from("/etc/auga-lens/style.css"))
        );
    }

    #[test]
    fn a_flag_stylesheet_beats_the_configured_one() {
        let mut settings = Settings::default();

        settings.set_style_css(PathBuf::from("/tmp/a.css"));

        assert_eq!(settings.style_css, Some(PathBuf::from("/tmp/a.css")));
    }

    #[test]
    fn the_rendering_names_every_key_a_settings_file_can_set() {
        let rendered = Settings::default().render(Path::new("/tmp/settings.scm"));

        for key in [
            "style-css:",
            "foreground:",
            "background:",
            "accent:",
            "border-color:",
            "border-width:",
            "radius:",
            "opacity:",
            "material:",
            "shadow:",
            "layer:",
            "output:",
            "lens-size:",
            "lens-zoom:",
            "lens-shape:",
            "lens-border:",
            "lens-dim:",
            "lens-crosshair:",
            "zoom-factor:",
            "zoom-min:",
            "zoom-max:",
            "zoom-step:",
            "picker-zoom:",
            "picker-grid:",
            "picker-format:",
            "key-hud:",
            "key-hud-position:",
            "key-hud-size:",
            "key-hud-timeout:",
            "osd:",
            "osd-position:",
            "osd-size:",
            "osd-timeout:",
            "watch-brightness:",
            "watch-volume:",
            "input-devices:",
            "capture-command:",
            "copy-command:",
        ] {
            assert!(rendered.contains(key), "{key} is not printed:\n{rendered}");
        }

        assert!(rendered.contains("config: /tmp/settings.scm"));
        assert!(rendered.contains("lens-size: 220"));
        assert!(rendered.contains("lens-shape: circle"));
        assert!(rendered.contains("key-hud-position: bottom-right"));
        assert!(rendered.contains("osd-position: bottom-center"));
        assert!(rendered.contains("material: plain"));
        assert!(rendered.contains("border-width: 1"));
        assert!(rendered.contains("shadow: false"));
        assert!(rendered.contains("picker-format: hex"));
        assert!(rendered.contains("output: -"));
        assert!(rendered.contains("input-devices: -"));
        assert!(rendered.contains("key-hud: true"));
    }
}
