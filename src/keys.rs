// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The keyboard, read straight from the kernel.
//!
//! Wayland gives an ordinary client no way to see a key that was not pressed
//! into its own window, and a key HUD has to see every key.  The devices in
//! `/dev/input/event*` do say — what is being typed is in the events the kernel
//! writes for a session that can read them — so this module opens each one a
//! user may read, decodes `struct input_event`, and reports the presses and
//! releases that are keys.  The pure half ([`key_name`], [`KeyHudState`],
//! [`decode_event`]) is tested without a keyboard.
//!
//! No device is a failure, not a crash: a session that does not let the user
//! read its input devices gets the rest of AugaLens, and a line on stderr saying
//! why the key HUD is off.

use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;
use std::sync::Arc;

/// The event type of a key: `EV_KEY` in `linux/input-event-codes.h`.
const EV_KEY: u16 = 1;
/// Keyboard and consumer key codes all sit below `BTN_*` (0x100), which is
/// where a mouse's buttons start; those are not keys a HUD should show.
const LAST_KEY_CODE: u16 = 0xff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: u16,
    pub action: Action,
}

/// The name of the key with this Linux keycode, as a HUD would print it.
///
/// Letters are capitals, modifiers are handled by [`modifier_name`] and the
/// symbols the presentation keys are usually shown with are the arrows and the
/// common glyphs: a key HUD is looked at from across a room.
pub fn key_name(code: u16) -> Option<&'static str> {
    Some(match code {
        1 => "Esc",
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "-",
        13 => "=",
        14 => "Backspace",
        15 => "Tab",
        16 => "Q",
        17 => "W",
        18 => "E",
        19 => "R",
        20 => "T",
        21 => "Y",
        22 => "U",
        23 => "I",
        24 => "O",
        25 => "P",
        26 => "[",
        27 => "]",
        28 => "Enter",
        29 => "Ctrl",
        30 => "A",
        31 => "S",
        32 => "D",
        33 => "F",
        34 => "G",
        35 => "H",
        36 => "J",
        37 => "K",
        38 => "L",
        39 => ";",
        40 => "'",
        41 => "`",
        42 => "Shift",
        43 => "\\",
        44 => "Z",
        45 => "X",
        46 => "C",
        47 => "V",
        48 => "B",
        49 => "N",
        50 => "M",
        51 => ",",
        52 => ".",
        53 => "/",
        54 => "Shift",
        55 => "*",
        56 => "Alt",
        57 => "Space",
        58 => "CapsLock",
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        69 => "NumLock",
        70 => "ScrollLock",
        71 => "KP 7",
        72 => "KP 8",
        73 => "KP 9",
        74 => "KP -",
        75 => "KP 4",
        76 => "KP 5",
        77 => "KP 6",
        78 => "KP +",
        79 => "KP 1",
        80 => "KP 2",
        81 => "KP 3",
        82 => "KP 0",
        83 => "KP .",
        87 => "F11",
        88 => "F12",
        96 => "KP Enter",
        97 => "Ctrl",
        98 => "KP /",
        99 => "Print",
        100 => "Alt",
        102 => "Home",
        103 => "↑",
        104 => "PageUp",
        105 => "←",
        106 => "→",
        107 => "End",
        108 => "↓",
        109 => "PageDown",
        110 => "Insert",
        111 => "Delete",
        113 => "Mute",
        114 => "Vol-",
        115 => "Vol+",
        116 => "Power",
        119 => "Pause",
        121 => "KP ,",
        125 => "Super",
        126 => "Super",
        127 => "Menu",
        128 => "Stop",
        139 => "Menu",
        158 => "Back",
        163 => "Next",
        164 => "Play/Pause",
        165 => "Previous",
        166 => "Stop",
        172 => "Home",
        173 => "Refresh",
        183 => "F13",
        184 => "F14",
        185 => "F15",
        186 => "F16",
        187 => "F17",
        188 => "F18",
        189 => "F19",
        190 => "F20",
        191 => "F21",
        192 => "F22",
        193 => "F23",
        194 => "F24",
        248 => "MicMute",
        _ => return None,
    })
}

/// Whether this key is a modifier (Ctrl, Alt, Shift, Super).  The left and
/// right copies of each are the same modifier, because a HUD shows the modifier
/// the way a person says it.
pub fn is_modifier(code: u16) -> bool {
    modifier_group(code).is_some()
}

/// Which modifier a key is: 0 Ctrl, 1 Alt, 2 Shift, 3 Super.  Used to show
/// held modifiers in the order a person reads them, not in the order the
/// fingers happened to land.
fn modifier_group(code: u16) -> Option<u8> {
    match code {
        29 | 97 => Some(0),
        56 | 100 => Some(1),
        42 | 54 => Some(2),
        125 | 126 => Some(3),
        _ => None,
    }
}

/// How a modifier is written on the HUD.
pub fn modifier_name(code: u16) -> Option<&'static str> {
    Some(match modifier_group(code)? {
        0 => "Ctrl",
        1 => "Alt",
        2 => "Shift",
        _ => "Super",
    })
}

/// What a key HUD is showing: which keys are down right now.
///
/// A quick tap goes down and up between two frames, so the surface keeps
/// showing the last state for a moment after the last release;
/// [`KeyHudState`] is only the truth of what is held, and the surface owns the
/// timer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyHudState {
    held: Vec<u16>,
}

impl KeyHudState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Note that `code` went down.  Answer whether that changed the HUD: an
    /// auto-repeat, a second keyboard repeating a held key, or a code with no
    /// name a HUD could print changes nothing.
    pub fn press(&mut self, code: u16) -> bool {
        if key_name(code).is_none() || self.held.contains(&code) {
            return false;
        }

        self.held.push(code);

        true
    }

    /// Note that `code` came up.  Answer whether that changed the HUD.
    pub fn release(&mut self, code: u16) -> bool {
        let Some(index) = self.held.iter().position(|held| *held == code) else {
            return false;
        };

        self.held.remove(index);

        true
    }

    pub fn clear(&mut self) {
        self.held.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The codes that are down, in the order they went down.
    pub fn held(&self) -> &[u16] {
        &self.held
    }

    /// What the HUD prints: each modifier that is held, once, in the order a
    /// person reads them, then every other held key in the order it went down.
    pub fn labels(&self) -> Vec<String> {
        let mut modifiers: Vec<(u8, String)> = Vec::new();

        for code in &self.held {
            if let (Some(group), Some(name)) = (modifier_group(*code), modifier_name(*code))
                && !modifiers.iter().any(|(seen, _)| *seen == group)
            {
                modifiers.push((group, name.to_owned()));
            }
        }

        modifiers.sort_by_key(|(group, _)| *group);

        let mut labels: Vec<String> = modifiers.into_iter().map(|(_, name)| name).collect();

        for code in &self.held {
            if !is_modifier(*code)
                && let Some(name) = key_name(*code)
            {
                labels.push(name.to_owned());
            }
        }

        labels
    }
}

/// Decode one `struct input_event` from the head of `bytes`, given the size of
/// its leading `struct timeval` on this platform (`size_of::<timeval>()`).
/// Answer the event type, its code and its value, or `None` when the record
/// is not whole.
pub fn decode_event(bytes: &[u8], time_bytes: usize) -> Option<(u16, u16, i32)> {
    let type_at = time_bytes;
    let code_at = type_at + 2;
    let value_at = code_at + 2;

    if bytes.len() < value_at + 4 {
        return None;
    }

    let event_type = u16::from_ne_bytes([bytes[type_at], bytes[type_at + 1]]);
    let code = u16::from_ne_bytes([bytes[code_at], bytes[code_at + 1]]);
    let value = i32::from_ne_bytes([
        bytes[value_at],
        bytes[value_at + 1],
        bytes[value_at + 2],
        bytes[value_at + 3],
    ]);

    Some((event_type, code, value))
}

/// The size of one `struct input_event` on this platform: the `timeval` at its
/// head, then `type` and `code` (`__u16` each) and `value` (`__s32`).
fn event_size() -> usize {
    time_bytes() + 8
}

/// The bytes of the `struct timeval` at the head of one `struct input_event`.
///
/// A `timeval` is `tv_sec` and `tv_usec`, two words: sixteen bytes on a
/// 64-bit machine and eight on a 32-bit one.  The single most important
/// constant here — a record read at the wrong offset is a record that never
/// happened, which is a key HUD that silently shows nothing.
fn time_bytes() -> usize {
    std::mem::size_of::<libc::timeval>()
}

/// Start reading every input device this user may read — or the `devices` a
/// settings file named — and call `report` for each key press and release.
/// `report` is called from the reader thread; a caller with a GTK main loop
/// hops to it with `glib::MainContext::invoke`.
///
/// With `devices` empty, every character device called `event*` in
/// `/dev/input` that can be opened is read.  A named device is read as it is,
/// whatever kind of file it is: a keyboard's event node in a session that
/// leaves most of `/dev/input` closed, or a recorded stream of events when the
/// HUD is being checked.
///
/// Answer how many devices were opened.  None readable is a sentence, not a
/// crash: the rest of the program works without a key HUD.
pub fn listen(
    report: impl Fn(KeyEvent) + Send + Sync + 'static,
    devices: &[PathBuf],
) -> Result<usize, String> {
    let report: Arc<dyn Fn(KeyEvent) + Send + Sync> = Arc::new(report);
    let named = !devices.is_empty();
    let candidates: Vec<PathBuf> = if named {
        devices.to_vec()
    } else {
        let directory = std::fs::read_dir("/dev/input")
            .map_err(|error| format!("cannot read /dev/input: {error}"))?;

        directory
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("event"))
            .filter(|entry| {
                entry
                    .metadata()
                    .is_ok_and(|metadata| metadata.file_type().is_char_device())
            })
            .map(|entry| entry.path())
            .collect()
    };
    let mut readable = Vec::new();

    for path in candidates {
        if let Ok(file) = File::open(&path) {
            readable.push((path, file));
        }
    }

    if readable.is_empty() {
        return Err(if named {
            format!(
                "none of the input devices the settings name could be read: {}",
                devices
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            "no input device is readable; add your user to the 'input' group to see the keys"
                .to_owned()
        });
    }

    let count = readable.len();

    for (path, file) in readable {
        let report = Arc::clone(&report);
        let name = path.display().to_string();
        let device = name.clone();

        std::thread::Builder::new()
            .name(format!("auga-lens-keys-{device}"))
            .spawn(move || read_device(file, &device, report))
            .map_err(|error| format!("could not start a reader for {name}: {error}"))?;
    }

    Ok(count)
}

fn read_device(mut file: File, name: &str, report: Arc<dyn Fn(KeyEvent) + Send + Sync>) {
    let size = event_size();
    let time_bytes = time_bytes();
    let mut buffer = vec![0u8; size * 64];

    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                eprintln!("auga-lens: stopped reading {name}: {error}");

                break;
            }
        };

        for record in buffer[..read].chunks_exact(size) {
            let Some((event_type, code, value)) = decode_event(record, time_bytes) else {
                continue;
            };

            if event_type != EV_KEY || code > LAST_KEY_CODE {
                continue;
            }

            match value {
                0 => report(KeyEvent {
                    code,
                    action: Action::Release,
                }),
                1 => report(KeyEvent {
                    code,
                    action: Action::Press,
                }),
                // A repeat is the key that is already down saying it is still
                // down: the HUD is already showing it.
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        Action, KeyEvent, KeyHudState, decode_event, is_modifier, key_name, modifier_name,
    };

    #[test]
    fn a_keycode_answers_the_name_a_keyboard_cap_would_have() {
        assert_eq!(key_name(1), Some("Esc"));
        assert_eq!(key_name(30), Some("A"));
        assert_eq!(key_name(42), Some("Shift"));
        assert_eq!(key_name(57), Some("Space"));
        assert_eq!(key_name(103), Some("↑"));
        assert_eq!(key_name(115), Some("Vol+"));
        assert_eq!(key_name(999), None);
    }

    #[test]
    fn the_four_modifiers_are_named_once_from_either_side() {
        for code in [29, 97] {
            assert!(is_modifier(code));
            assert_eq!(modifier_name(code), Some("Ctrl"));
        }

        for code in [56, 100] {
            assert!(is_modifier(code));
            assert_eq!(modifier_name(code), Some("Alt"));
        }

        for code in [42, 54] {
            assert!(is_modifier(code));
            assert_eq!(modifier_name(code), Some("Shift"));
        }

        for code in [125, 126] {
            assert!(is_modifier(code));
            assert_eq!(modifier_name(code), Some("Super"));
        }

        assert!(!is_modifier(30));
        assert_eq!(modifier_name(30), None);
    }

    #[test]
    fn a_hud_shows_modifiers_in_reading_order_and_keys_in_pressing_order() {
        let mut state = KeyHudState::new();

        assert!(state.is_empty());
        assert!(state.press(30));
        assert!(state.press(29));
        assert!(state.press(42));
        // Auto-repeat of a key that is already down changes nothing, and
        // neither does a key the HUD has no name to print.
        assert!(!state.press(30));
        assert!(!state.press(999));
        assert!(!state.press(0x110));
        assert_eq!(state.labels(), vec!["Ctrl", "Shift", "A"]);

        assert!(state.press(56));
        assert_eq!(state.labels(), vec!["Ctrl", "Alt", "Shift", "A"]);

        // Both copies of one modifier are one word on the HUD.
        assert!(state.press(54));
        assert_eq!(state.labels(), vec!["Ctrl", "Alt", "Shift", "A"]);

        // A key that is not held answers nothing, and a second release of one
        // that was is not a change either.
        assert!(!state.release(97));
        assert!(state.release(54));
        assert!(!state.release(54));
        assert_eq!(state.labels(), vec!["Ctrl", "Alt", "Shift", "A"]);

        for code in [30, 29, 42, 56] {
            assert!(state.release(code));
        }
        assert!(state.is_empty());
        assert!(state.labels().is_empty());

        state.press(1);
        state.clear();
        assert!(state.is_empty());
    }

    #[test]
    fn an_input_event_is_read_from_the_bytes_the_kernel_writes() {
        // A 64-bit `input_event`: 16 bytes of timeval, then type, code, value.
        // The offsets are the kernel's, not this program's: a record laid out
        // any other way is a record the reader must not decode.
        let mut bytes = vec![0u8; 24];

        bytes[16..18].copy_from_slice(&1u16.to_ne_bytes()); // EV_KEY
        bytes[18..20].copy_from_slice(&30u16.to_ne_bytes()); // KEY_A
        bytes[20..24].copy_from_slice(&1i32.to_ne_bytes()); // pressed

        assert_eq!(decode_event(&bytes, 16), Some((1, 30, 1)));

        bytes[20..24].copy_from_slice(&0i32.to_ne_bytes());
        assert_eq!(decode_event(&bytes, 16), Some((1, 30, 0)));

        assert_eq!(decode_event(&bytes[..20], 16), None);

        // And the size the reader uses for this platform is the one the
        // kernel writes: a `timeval` and three words on a 64-bit machine.
        if std::mem::size_of::<usize>() == 8 {
            assert_eq!(super::time_bytes(), 16);
            assert_eq!(super::event_size(), 24);
        }
    }

    #[test]
    fn a_named_device_is_read_and_reports_its_events() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("events");
        let time = std::mem::size_of::<libc::timeval>();
        let mut stream = Vec::new();

        // Ctrl down, A down, A up: the bytes the kernel writes for them.
        for (code, value) in [(29u16, 1i32), (30u16, 1), (30u16, 0)] {
            stream.extend(vec![0u8; time]);
            stream.extend_from_slice(&1u16.to_ne_bytes());
            stream.extend_from_slice(&code.to_ne_bytes());
            stream.extend_from_slice(&value.to_ne_bytes());
        }

        std::fs::write(&path, stream).expect("write the stream");

        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let count = super::listen(
            move |event| {
                let _ = sender.lock().expect("the channel").send(event);
            },
            std::slice::from_ref(&path),
        )
        .expect("the named device is read");

        assert_eq!(count, 1);
        assert_eq!(
            receiver.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(KeyEvent {
                code: 29,
                action: Action::Press
            })
        );
        assert_eq!(
            receiver.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(KeyEvent {
                code: 30,
                action: Action::Press
            })
        );
        assert_eq!(
            receiver.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(KeyEvent {
                code: 30,
                action: Action::Release
            })
        );
    }

    #[test]
    fn a_named_device_that_cannot_be_read_is_a_sentence() {
        let error = super::listen(|_| {}, &[PathBuf::from("/nonexistent/event9")])
            .expect_err("nothing was opened");

        assert!(error.contains("/nonexistent/event9"), "{error}");
    }

    #[test]
    fn a_key_event_carries_the_code_and_the_direction() {
        assert_eq!(
            KeyEvent {
                code: 30,
                action: Action::Press
            },
            KeyEvent {
                code: 30,
                action: Action::Press
            }
        );
    }
}
