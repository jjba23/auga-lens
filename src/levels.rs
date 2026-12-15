// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! What the OSD watches: the backlight in sysfs and the sink's volume.
//!
//! A desktop draws a card when the brightness or the volume moves, whoever moved
//! it: the key, a slider, a script.  There is no single place where a Linux
//! session announces both, so AugaLens reads each where its session keeps it:
//!
//! - *Brightness* is an attribute file — `/sys/class/backlight/*/brightness` —
//!   and reading one small file four times a second costs nothing.
//! - *Volume* is the sound server's, asked through the tools a session already
//!   has: `pactl subscribe` says when a sink changed, `pactl get-sink-volume`
//!   says what it is now, and `wpctl` answers the same question on a
//!   WirePlumber session without `pactl`.  No audio library and no sound
//!   server API: the two programs a desktop already runs are the whole
//!   dependency.
//!
//! Both watchers announce only a *change*: the value a session starts with is
//! noted, not drawn, so starting the daemon does not flash a card nobody asked
//! for.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk::glib;
use gtk4 as gtk;

/// What a level is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Brightness,
    Volume,
}

/// One reading: a level in percent, and whether the thing is muted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub value: u8,
    pub muted: bool,
}

/// The directory of the first backlight device that answers.
///
/// A machine with a panel and a keyboard backlight has more than one entry, and
/// only the panel's carries a `max_brightness` that a percentage can be read
/// from; the first one that has both files is the one the card follows.
pub fn backlight_directory() -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/backlight").ok()?;

    for entry in entries.flatten() {
        let path = entry.path();

        if path.join("brightness").is_file() && path.join("max_brightness").is_file() {
            return Some(path);
        }
    }

    None
}

/// The brightness of one backlight device as a percentage, rounded to the
/// nearest whole number.
pub fn read_brightness(directory: &Path) -> Option<u8> {
    let brightness: u64 = std::fs::read_to_string(directory.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let maximum: u64 = std::fs::read_to_string(directory.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;

    if maximum == 0 {
        return None;
    }

    Some((((brightness * 100 + maximum / 2) / maximum).min(100)) as u8)
}

/// The first percentage `pactl get-sink-volume` prints: `Volume: front-left:
/// 26214 /  40% / -23.88 dB, ...` is 40.
pub fn parse_pactl_volume(text: &str) -> Option<u8> {
    let percent = text.find('%')?;
    let digits: String = text[..percent]
        .chars()
        .rev()
        .take_while(|character| character.is_ascii_digit())
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();

    if digits.is_empty() {
        return None;
    }

    digits.parse::<u32>().ok().map(|value| value.min(100) as u8)
}

/// `Mute: yes` is muted, `Mute: no` is not.
pub fn parse_pactl_mute(text: &str) -> Option<bool> {
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("Mute:"))?;
    let value = line.split_once(':')?.1.trim();

    match value {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

/// `Volume: 0.40` (and `[MUTED]` when it is) from `wpctl get-volume`.
pub fn parse_wpctl(text: &str) -> Option<Level> {
    let line = text.lines().next()?;
    let value = line.split_once(':')?.1.trim();
    let muted = value.contains("[MUTED]");
    let number: f64 = value.split_whitespace().next()?.parse().ok()?;

    Some(Level {
        value: (number * 100.0).round().clamp(0.0, 100.0) as u8,
        muted,
    })
}

/// The default sink's level, from `pactl` when PulseAudio or PipeWire-pulse
/// answers, and from `wpctl` otherwise.
pub fn read_volume() -> Option<Level> {
    if let Some(value) = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"])
        .and_then(|text| parse_pactl_volume(&text))
    {
        let muted = run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
            .and_then(|text| parse_pactl_mute(&text))
            .unwrap_or(false);

        return Some(Level { value, muted });
    }

    run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]).and_then(|text| parse_wpctl(&text))
}

fn run(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;

    if !output.status.success() {
        return None;
    }

    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The two watchers, and the two switches a settings reload turns.
///
/// The brightness timer lives on the GLib main loop; the volume reader is a
/// thread that hops back to the main loop with each change, because the OSD
/// is a GTK surface and GTK is only touched from the thread that owns it.
pub struct Watcher {
    brightness: Arc<AtomicBool>,
    volume: Arc<AtomicBool>,
    source: Option<glib::SourceId>,
}

impl Watcher {
    /// Turn either watcher on or off while the daemon stays running.
    pub fn set_enabled(&self, brightness: bool, volume: bool) {
        self.brightness.store(brightness, Ordering::Relaxed);
        self.volume.store(volume, Ordering::Relaxed);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
}

/// Start watching the backlight and the default sink, and call `on_change`
/// from the main thread whenever either moves.
pub fn watch(
    on_change: impl Fn(Kind, Level) + Send + Sync + 'static,
    brightness: bool,
    volume: bool,
) -> Watcher {
    let on_change: Arc<dyn Fn(Kind, Level) + Send + Sync> = Arc::new(on_change);
    let enabled_brightness = Arc::new(AtomicBool::new(brightness));
    let enabled_volume = Arc::new(AtomicBool::new(volume));

    // ---- Brightness -------------------------------------------------------
    let flag = Arc::clone(&enabled_brightness);
    let report = Arc::clone(&on_change);
    let backlight = backlight_directory();
    let mut last_brightness: Option<u8> = None;
    let source = glib::timeout_add_local(Duration::from_millis(250), move || {
        if flag.load(Ordering::Relaxed)
            && let Some(level) = backlight.as_deref().and_then(read_brightness)
            && last_brightness != Some(level)
        {
            let first = last_brightness.is_none();

            last_brightness = Some(level);

            if !first {
                report(
                    Kind::Brightness,
                    Level {
                        value: level,
                        muted: false,
                    },
                );
            }
        }

        glib::ControlFlow::Continue
    });

    // ---- Volume -----------------------------------------------------------
    let flag = Arc::clone(&enabled_volume);
    let report = Arc::clone(&on_change);

    let _ = std::thread::Builder::new()
        .name("auga-lens-volume".to_owned())
        .spawn(move || {
            let mut last: Option<Level> = None;
            let check = |last: &mut Option<Level>| {
                if !flag.load(Ordering::Relaxed) {
                    return;
                }

                let Some(level) = read_volume() else {
                    return;
                };

                if *last == Some(level) {
                    return;
                }

                let first = last.is_none();

                *last = Some(level);

                if first {
                    return;
                }

                let report = Arc::clone(&report);

                crate::on_main_thread(move || report(Kind::Volume, level));
            };

            // Event driven first: `pactl subscribe` prints a line whenever a
            // sink, a card or the server changes.
            if let Ok(mut child) = Command::new("pactl")
                .arg("subscribe")
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(stdout) = child.stdout.take() {
                    check(&mut last);

                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        if line.contains("sink") || line.contains("server") || line.contains("card")
                        {
                            check(&mut last);
                        }
                    }
                }

                let _ = child.kill();
            }

            // Without a subscription (no `pactl`, or the stream ended) the
            // same question is asked twice a second.
            loop {
                check(&mut last);
                std::thread::sleep(Duration::from_millis(500));
            }
        });

    Watcher {
        brightness: enabled_brightness,
        volume: enabled_volume,
        source: Some(source),
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, parse_pactl_mute, parse_pactl_volume, parse_wpctl, read_brightness};

    #[test]
    fn a_brightness_is_a_percentage_of_what_the_device_calls_full() {
        let directory = tempfile::tempdir().expect("a temporary directory");

        std::fs::write(directory.path().join("brightness"), "1024\n").expect("write");
        std::fs::write(directory.path().join("max_brightness"), "2048\n").expect("write");

        assert_eq!(read_brightness(directory.path()), Some(50));

        std::fs::write(directory.path().join("brightness"), "2048\n").expect("write");
        assert_eq!(read_brightness(directory.path()), Some(100));

        // A device that calls nothing full has no percentage to give.
        std::fs::write(directory.path().join("max_brightness"), "0\n").expect("write");
        assert_eq!(read_brightness(directory.path()), None);

        // A directory that has no attribute at all answers nothing.
        assert_eq!(read_brightness(&directory.path().join("absent")), None);
    }

    #[test]
    fn pactl_answers_what_the_sink_is_at() {
        let volume = "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 26214 /  40% / -23.88 dB\n";

        assert_eq!(parse_pactl_volume(volume), Some(40));
        assert_eq!(parse_pactl_volume("Volume: 0 / 120% / 0 dB"), Some(100));
        assert_eq!(parse_pactl_volume("Volume: 0 / 0% / -inf dB"), Some(0));
        assert_eq!(parse_pactl_volume("no percentage here"), None);
        assert_eq!(parse_pactl_volume(""), None);

        assert_eq!(parse_pactl_mute("Mute: yes\n"), Some(true));
        assert_eq!(parse_pactl_mute("Mute: no\n"), Some(false));
        assert_eq!(parse_pactl_mute("Mute: perhaps\n"), None);
        assert_eq!(parse_pactl_mute(""), None);
    }

    #[test]
    fn wpctl_answers_the_volume_and_the_mute_in_one_line() {
        assert_eq!(
            parse_wpctl("Volume: 0.40\n"),
            Some(Level {
                value: 40,
                muted: false
            })
        );
        assert_eq!(
            parse_wpctl("Volume: 0.00 [MUTED]\n"),
            Some(Level {
                value: 0,
                muted: true
            })
        );
        assert_eq!(
            parse_wpctl("Volume: 1.20 [MUTED]"),
            Some(Level {
                value: 100,
                muted: true
            })
        );
        assert_eq!(parse_wpctl("no volume here"), None);
    }
}
