// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! AugaLens's own Scheme configuration, read without a shell and without a
//! display: every key the language exposes, the defaults a file that says
//! nothing keeps, the names it refuses, and the two failures — a file that
//! raises and a file that is not there.
//!
//! The decoded settings are checked through the library ([`auga_lens::settings`]),
//! and the program is run to prove `--print-config` is headless: once for a
//! complete file, once for a broken one.
//!
//! The test binary has its own `main` (`harness = false`) because Guile is
//! global and thread-affine, and libtest's worker threads are exactly what a
//! thread-affine runtime cannot be handed to.

use std::path::{Path, PathBuf};
use std::process::Command;

use auga_lens::settings::{self, Settings};
use auga_lens::{ColourFormat, LensShape, Material, Position, SurfaceLayer, VERSION};

fn write(directory: &Path, name: &str, body: &str) -> PathBuf {
    let path = directory.join(name);

    std::fs::write(&path, body).expect("write the settings file");

    path
}

/// The program the test binary was built beside.  `--print-config` returns
/// before GTK is started, so running it needs no display.
fn program() -> &'static str {
    env!("CARGO_BIN_EXE_auga-lens")
}

fn print_config(config: &Path) -> std::process::Output {
    Command::new(program())
        .arg("--print-config")
        .arg("--config")
        .arg(config)
        .output()
        .expect("run the program")
}

fn main() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let home = std::env::var("HOME").unwrap_or_default();

    // A complete configuration: every key the language exposes, each one away
    // from its default so a key that is not read cannot pass by accident.
    let config = write(
        directory.path(),
        "full.scm",
        r##"
(use-modules (auga-lens config))
(auga-lens!
 #:style-css "~/auga-lens-style.css"
 #:foreground "#ebdbb2"
 #:background "#1d2021"
 #:accent "#83a598"
 #:border-color "rgba(235, 219, 178, 0.2)"
 #:border-width 3
 #:radius 20
 #:opacity 0.8
 #:material 'glass
 #:shadow? #t
 #:font "Iosevka"
 #:font-size "11pt"
 #:layer 'top
 #:output "eDP-1"
 #:margin 24
 #:top-margin 30
 #:lens-size 300
 #:lens-zoom 4
 #:lens-shape 'square
 #:lens-border 5
 #:lens-dim 0.5
 #:lens-crosshair? #f
 #:zoom-factor 3
 #:zoom-min 1.5
 #:zoom-max 12
 #:zoom-step 0.75
 #:picker-zoom 20
 #:picker-grid? #f
 #:picker-format 'rgb
 #:key-hud? #f
 #:key-hud-position 'top-left
 #:key-hud-size 40
 #:key-hud-timeout 2500
 #:osd? #f
 #:osd-position 'bottom-left
 #:osd-size 320
 #:osd-timeout 2000
 #:watch-brightness? #f
 #:watch-volume? #f
 #:watch-media? #f
 #:media-player "spotify"
 #:input-devices (list "/dev/input/event3" "/dev/input/event7")
 #:capture-command "wayshot"
 #:copy-command "wl-copy")
"##,
    );
    let settings = settings::load(&config).expect("the configuration is read");

    assert_eq!(
        settings.style_css,
        Some(PathBuf::from(format!("{home}/auga-lens-style.css")))
    );
    assert_eq!(settings.foreground, "#ebdbb2");
    assert_eq!(settings.background, "#1d2021");
    assert_eq!(settings.accent, "#83a598");
    assert_eq!(
        settings.border_color.as_deref(),
        Some("rgba(235, 219, 178, 0.2)")
    );
    assert_eq!(settings.border_width, 3);
    assert_eq!(settings.radius, 20);
    assert_eq!(settings.opacity, 0.8);
    assert_eq!(settings.material, Material::Glass);
    assert!(settings.shadow);
    assert_eq!(settings.font.as_deref(), Some("Iosevka"));
    assert_eq!(settings.font_size.as_deref(), Some("11pt"));
    assert_eq!(settings.layer, SurfaceLayer::Top);
    assert_eq!(settings.output.as_deref(), Some("eDP-1"));
    assert_eq!(settings.margin, 24);
    assert_eq!(settings.top_margin, 30);
    assert_eq!(settings.lens_size, 300);
    assert_eq!(settings.lens_zoom, 4.0);
    assert_eq!(settings.lens_shape, LensShape::Square);
    assert_eq!(settings.lens_border, 5.0);
    assert_eq!(settings.lens_dim, 0.5);
    assert!(!settings.lens_crosshair);
    assert_eq!(settings.zoom_factor, 3.0);
    assert_eq!(settings.zoom_min, 1.5);
    assert_eq!(settings.zoom_max, 12.0);
    assert_eq!(settings.zoom_step, 0.75);
    assert_eq!(settings.picker_zoom, 20.0);
    assert!(!settings.picker_grid);
    assert_eq!(settings.picker_format, ColourFormat::Rgb);
    assert!(!settings.key_hud);
    assert_eq!(settings.key_hud_position, Position::TopLeft);
    assert_eq!(settings.key_hud_size, 40);
    assert_eq!(settings.key_hud_timeout, 2500);
    assert!(!settings.osd);
    assert_eq!(settings.osd_position, Position::BottomLeft);
    assert_eq!(settings.osd_size, 320);
    assert_eq!(settings.osd_timeout, 2000);
    assert!(!settings.watch_brightness);
    assert!(!settings.watch_volume);
    assert!(!settings.watch_media);
    assert_eq!(settings.media_player.as_deref(), Some("spotify"));
    assert_eq!(
        settings.input_devices,
        vec![
            PathBuf::from("/dev/input/event3"),
            PathBuf::from("/dev/input/event7")
        ]
    );
    assert_eq!(settings.capture_command.as_deref(), Some("wayshot"));
    assert_eq!(settings.copy_command.as_deref(), Some("wl-copy"));

    // A file that says nothing keeps today's defaults: the same values the
    // Rust type has, key by key.
    let defaults = settings::load(&write(
        directory.path(),
        "empty.scm",
        "(use-modules (auga-lens config))\n(auga-lens!)\n",
    ))
    .expect("an empty configuration is read");
    let built_in = Settings::default();

    assert_eq!(defaults, built_in);

    // A file that stops calling `(auga-lens!)` goes back to the defaults rather
    // than keeping the settings the previous save asked for.
    let forgotten = settings::load(&write(
        directory.path(),
        "forgotten.scm",
        "(use-modules (auga-lens config))\n;; nothing configured any more\n",
    ))
    .expect("a file that configures nothing is read");

    assert_eq!(forgotten, built_in);

    // `#f` is a value: it turns a boolean off and names no file or output.
    let unset = settings::load(&write(
        directory.path(),
        "unset.scm",
        "(use-modules (auga-lens config))\n\
         (auga-lens! #:key-hud? #f #:osd? #f #:style-css #f #:output #f #:font #f)\n",
    ))
    .expect("a boolean off and a value unset are read");

    assert!(!unset.key_hud);
    assert!(!unset.osd);
    assert_eq!(unset.style_css, None);
    assert_eq!(unset.output, None);
    assert_eq!(unset.font, None);
    assert!(unset.input_devices.is_empty());

    // One input device may be a bare string, with its `~` expanded.
    let one_device = settings::load(&write(
        directory.path(),
        "one-device.scm",
        "(use-modules (auga-lens config)) (auga-lens! #:input-devices \"~/event3\")\n",
    ))
    .expect("one named input device is read");

    assert_eq!(
        one_device.input_devices,
        vec![PathBuf::from(format!("{home}/event3"))]
    );

    // A name may be written as a symbol or as a string, in any case, and the
    // bounds are the program's own.
    let names = settings::load(&write(
        directory.path(),
        "names.scm",
        "(use-modules (auga-lens config))\n\
         (auga-lens! #:lens-shape \"Square\" #:picker-format \"HSL\" \
          #:key-hud-position 'Top-Right #:osd-position \"Bottom-Center\" \
          #:layer \"TOP\" #:lens-size 999999 #:lens-zoom 0.01 \
          #:key-hud-size 1 #:key-hud-timeout 5 #:osd-timeout 999999 \
          #:zoom-min 40 #:zoom-max 2 #:zoom-factor 400)\n",
    ))
    .expect("string names and out-of-range numbers are read");

    assert_eq!(names.lens_shape, LensShape::Square);
    assert_eq!(names.picker_format, ColourFormat::Hsl);
    assert_eq!(names.key_hud_position, Position::TopRight);
    assert_eq!(names.osd_position, Position::BottomCenter);
    assert_eq!(names.layer, SurfaceLayer::Top);
    assert_eq!(names.lens_size, settings::MAX_LENS_SIZE);
    assert_eq!(names.lens_zoom, settings::MIN_LENS_ZOOM);
    assert_eq!(names.key_hud_size, 10);
    assert_eq!(names.key_hud_timeout, 200);
    assert_eq!(names.osd_timeout, 10_000);
    // The two ends are put back in order before the factor is clamped.
    assert!(names.zoom_min <= names.zoom_max);
    assert_eq!(names.zoom_factor, names.zoom_max);

    // A key the language does not know is ignored, and the file still loads:
    // a settings file written for a newer AugaLens still works here.
    let extended = settings::load(&write(
        directory.path(),
        "extended.scm",
        "(use-modules (auga-lens config))\n(auga-lens! #:lens-size 200 #:future-key 1)\n",
    ))
    .expect("an unknown keyword is ignored");

    assert_eq!(extended.lens_size, 200);

    // A file may use the language's own helpers, because the file is Scheme
    // and not a format.
    let helpers = settings::load(&write(
        directory.path(),
        "helpers.scm",
        r#"
(use-modules (auga-lens config))
(auga-lens! #:style-css (auga-lens-expand "~/auga-lens/style.css"))
"#,
    ))
    .expect("the helpers are read");

    assert_eq!(
        helpers.style_css,
        Some(PathBuf::from(format!("{home}/auga-lens/style.css")))
    );

    // A value whose name is wrong is reported, with the names that would have
    // worked — a typo must not silently become the default.
    for (name, body, wanted) in [
        ("bad-shape.scm", "(auga-lens! #:lens-shape 'oval)", "circle"),
        (
            "bad-position.scm",
            "(auga-lens! #:key-hud-position 'middle)",
            "bottom-center",
        ),
        (
            "bad-format.scm",
            "(auga-lens! #:picker-format 'cmyk)",
            "hex",
        ),
        ("bad-layer.scm", "(auga-lens! #:layer 'below)", "overlay"),
        (
            "bad-whole.scm",
            "(auga-lens! #:lens-size -5)",
            "whole number",
        ),
        (
            "bad-real.scm",
            "(auga-lens! #:opacity \"half\")",
            "non-negative number",
        ),
        (
            "bad-bool.scm",
            "(auga-lens! #:osd? 'yes)",
            "expects #t or #f",
        ),
        (
            "bad-material.scm",
            "(auga-lens! #:material 'marble)",
            "plain",
        ),
    ] {
        let broken = write(
            directory.path(),
            name,
            &format!("(use-modules (auga-lens config))\n{body}\n"),
        );
        let error = settings::load(&broken).expect_err("the name is refused");

        assert!(
            error.contains(wanted),
            "{name}: '{error}' does not mention '{wanted}'"
        );
    }

    // A file that raises is an error, not a panic.
    let broken = write(
        directory.path(),
        "broken.scm",
        "(use-modules (auga-lens config)) (auga-lens! #:lens-size (list",
    );

    assert!(settings::load(&broken).is_err());

    // A missing file is the defaults, not a failure: a machine with nothing
    // configured runs on the built-in palette.
    assert_eq!(
        settings::load(&directory.path().join("absent.scm"))
            .expect("a missing file is the defaults"),
        built_in
    );

    // `--print-config` needs no display, and prints what the program will use.
    let printed = print_config(&config);

    assert!(
        printed.status.success(),
        "{}",
        String::from_utf8_lossy(&printed.stderr)
    );

    let output = String::from_utf8_lossy(&printed.stdout);

    assert!(
        output.contains(&format!("auga-lens {VERSION} settings")),
        "{output}"
    );
    assert!(output.contains("lens-size: 300"), "{output}");
    assert!(output.contains("lens-shape: square"), "{output}");
    assert!(output.contains("lens-zoom: 4"), "{output}");
    assert!(output.contains("lens-crosshair: false"), "{output}");
    assert!(output.contains("key-hud: false"), "{output}");
    assert!(output.contains("key-hud-position: top-left"), "{output}");
    assert!(output.contains("osd-position: bottom-left"), "{output}");
    assert!(output.contains("watch-media: false"), "{output}");
    assert!(output.contains("media-player: spotify"), "{output}");
    assert!(output.contains("picker-format: rgb"), "{output}");
    assert!(output.contains("material: glass"), "{output}");
    assert!(output.contains("border-width: 3"), "{output}");
    assert!(output.contains("shadow: true"), "{output}");
    assert!(output.contains("layer: top"), "{output}");
    assert!(output.contains("output: eDP-1"), "{output}");
    assert!(
        output.contains("input-devices: /dev/input/event3, /dev/input/event7"),
        "{output}"
    );
    assert!(output.contains("capture-command: wayshot"), "{output}");
    assert!(output.contains("copy-command: wl-copy"), "{output}");

    // A broken file is reported and the program does not pretend it read it.
    let printed = print_config(&broken);

    assert!(!printed.status.success());
    assert!(printed.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&printed.stderr).contains("Scheme raised an exception"),
        "{}",
        String::from_utf8_lossy(&printed.stderr)
    );

    // A missing file prints the defaults, because that is what starts.
    let printed = print_config(&directory.path().join("absent.scm"));

    assert!(printed.status.success());

    let output = String::from_utf8_lossy(&printed.stdout);

    assert!(output.contains("lens-size: 220"), "{output}");
    assert!(output.contains("key-hud: true"), "{output}");
    assert!(
        output.contains("key-hud-position: bottom-right"),
        "{output}"
    );
    assert!(output.contains("osd-position: bottom-center"), "{output}");
    assert!(output.contains("watch-media: true"), "{output}");
    assert!(output.contains("media-player: -"), "{output}");

    // The Scheme the language lives in is never the working directory.
    for path in settings::scheme_paths() {
        assert!(path.is_absolute(), "{} is relative", path.display());
    }

    println!("auga-lens config: ok");
}
