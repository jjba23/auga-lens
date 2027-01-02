// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! What the OSD watches for media: the player the session is running.
//!
//! Where the backlight is a file and the volume is the sound server's program,
//! what is playing is announced on the session bus: every MPRIS player owns a
//! name under `org.mpris.MediaPlayer2.`, exports `org.mpris.MediaPlayer2.Player`
//! at `/org/mpris/MediaPlayer2`, and emits `PropertiesChanged` when its track or
//! its play state moves.  AugaLens reads that with GIO — the D-Bus client GTK
//! already brings — so there is no new dependency and no `playerctl` to run.
//!
//! Like the other watchers, only a *change* is announced: whatever was playing
//! when the daemon started is noted, not drawn, so starting the daemon does not
//! flash a card nobody asked for.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gtk::gio;
use gtk::glib;
use gtk::glib::prelude::ToVariant;
use gtk4 as gtk;

/// Every MPRIS player owns a name under this prefix.
const BUS_PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Where every player exports both its interfaces.
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
/// The interface `PlaybackStatus` and `Metadata` belong to.
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
/// The interface a property is read through.
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
/// How long one question to a player may take.  A player is a process on this
/// machine, so a call that takes longer is a player that has stopped
/// answering, and the card is worth more than the answer.
const TIMEOUT_MS: i32 = 400;

/// What a player says it is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Playback {
    Playing,
    Paused,
    /// Stopped, or a state this build does not know: a card that says nothing
    /// about the play state is better than one that guesses "Playing".
    #[default]
    Stopped,
}

impl Playback {
    /// MPRIS spells these `Playing`, `Paused` and `Stopped`.
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "Playing" => Self::Playing,
            "Paused" => Self::Paused,
            _ => Self::Stopped,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
        }
    }
}

/// One track, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    /// The player's own name, without the `org.mpris.MediaPlayer2.` prefix:
    /// `spotify`, `firefox.instance_1_42`.
    pub player: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub playback: Playback,
}

impl NowPlaying {
    /// The line under the title: the artists, the album when there is one, and
    /// the player itself when the track names neither.
    pub fn detail(&self) -> String {
        let artists = self.artists.join(", ");

        match (artists.is_empty(), self.album.as_deref()) {
            (false, Some(album)) => format!("{artists} — {album}"),
            (false, None) => artists,
            (true, Some(album)) => album.to_owned(),
            (true, None) => self.player.clone(),
        }
    }
}

/// The session bus, when there is one.  A session without a bus is not an
/// error: there is nothing playing to draw a card about.
fn session() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok()
}

/// Every MPRIS player on the bus, by the name it owns.
pub fn players(connection: &gio::DBusConnection) -> Vec<String> {
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        None,
        gio::DBusCallFlags::NONE,
        TIMEOUT_MS,
        None::<&gio::Cancellable>,
    );

    let Ok(reply) = reply else {
        return Vec::new();
    };

    let names: Vec<String> = reply
        .try_child_value(0)
        .and_then(|names| names.get())
        .unwrap_or_default();

    names
        .into_iter()
        .filter(|name| name.starts_with(BUS_PREFIX))
        .collect()
}

/// The player's own name: `org.mpris.MediaPlayer2.spotify` is `spotify`.
pub fn player_name(bus_name: &str) -> String {
    bus_name
        .strip_prefix(BUS_PREFIX)
        .unwrap_or(bus_name)
        .to_owned()
}

/// What `name` is playing, or `None` when it has nothing to show: a player
/// that is stopped, or that answers no title, has no card worth drawing.
pub fn read(connection: &gio::DBusConnection, name: &str) -> Option<NowPlaying> {
    let parameters = (PLAYER_INTERFACE,).to_variant();
    let reply = connection
        .call_sync(
            Some(name),
            OBJECT_PATH,
            PROPERTIES_INTERFACE,
            "GetAll",
            Some(&parameters),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
            None::<&gio::Cancellable>,
        )
        .ok()?;
    let properties: HashMap<String, glib::Variant> = reply.try_child_value(0)?.get()?;

    properties_to_now_playing(name, &properties)
}

/// One player's properties, read as MPRIS writes them: `PlaybackStatus` and a
/// `Metadata` dictionary whose `xesam:` keys carry the text.
fn properties_to_now_playing(
    name: &str,
    properties: &HashMap<String, glib::Variant>,
) -> Option<NowPlaying> {
    let playback = properties
        .get("PlaybackStatus")
        .and_then(|status| status.get::<String>())
        .map(|status| Playback::parse(&status))
        .unwrap_or_default();
    let metadata: HashMap<String, glib::Variant> = properties
        .get("Metadata")?
        .get::<HashMap<String, glib::Variant>>()?;
    let title = text(metadata.get("xesam:title"))?;
    let artists = metadata
        .get("xesam:artist")
        .and_then(|artists| artists.get::<Vec<String>>())
        .unwrap_or_default()
        .into_iter()
        .map(|artist| artist.trim().to_owned())
        .filter(|artist| !artist.is_empty())
        .collect();
    let album = text(metadata.get("xesam:album"));

    Some(NowPlaying {
        player: player_name(name),
        title,
        artists,
        album,
        playback,
    })
}

/// A metadata entry that is text, trimmed, and `None` when it says nothing.
fn text(value: Option<&glib::Variant>) -> Option<String> {
    value
        .and_then(|value| value.get::<String>())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// What is playing now: the player `preferred` names, or else one that is
/// playing, or else the first that has a track.
///
/// A session can have more than one player on the bus (a browser tab and a
/// music player, say).  Following a named one is what `#:media-player` is for;
/// without it, a player that is *playing* is what the card is about, because a
/// paused player that nobody is listening to is not news.
pub fn current(preferred: Option<&str>) -> Option<NowPlaying> {
    let connection = session()?;

    current_on(&connection, preferred)
}

fn current_on(connection: &gio::DBusConnection, preferred: Option<&str>) -> Option<NowPlaying> {
    let names = players(connection);

    if let Some(wanted) = preferred.map(str::trim).filter(|name| !name.is_empty()) {
        // `#:media-player "spotify"` and `#:media-player
        // "org.mpris.MediaPlayer2.spotify" name the same player.
        let wanted = player_name(wanted);

        let name = names
            .into_iter()
            .find(|name| player_name(name).eq_ignore_ascii_case(&wanted))?;

        return read(connection, &name);
    }

    let mut first: Option<NowPlaying> = None;

    for name in names {
        let Some(now) = read(connection, &name) else {
            continue;
        };

        if now.playback == Playback::Playing {
            return Some(now);
        }

        if first.is_none() {
            first = Some(now);
        }
    }

    first
}

/// The media watcher: one subscription to the bus, and the two switches a
/// settings reload turns.
pub struct Watcher {
    enabled: Arc<AtomicBool>,
    player: Arc<Mutex<Option<String>>>,
    /// What the card last said, so a player that announces a property the card
    /// does not show — a position, a volume — draws nothing.
    last: Arc<Mutex<Option<NowPlaying>>>,
    /// Dropping the subscription is what unsubscribes.
    _subscription: Option<gio::SignalSubscription>,
}

impl Watcher {
    /// Turn the watcher on or off while the daemon stays running.  Turning it
    /// on notes what is playing without drawing it, so a save does not pop a
    /// card for a track that started while the watcher was off.
    pub fn set_enabled(&self, enabled: bool) {
        let was = self.enabled.swap(enabled, Ordering::Relaxed);

        if enabled && !was {
            self.forget();
        }
    }

    /// Follow another player.  A reload that names one is a change like any
    /// other: what plays then is the new player's, not a change in what plays.
    pub fn set_player(&self, player: Option<String>) {
        let changed = match self.player.lock() {
            Ok(mut current) => {
                let changed = *current != player;

                *current = player;

                changed
            }
            Err(_) => false,
        };

        if changed {
            self.forget();
        }
    }

    fn forget(&self) {
        if let Ok(mut last) = self.last.lock() {
            *last = None;
        }
    }
}

/// Start watching the session's players, and call `on_change` from the main
/// thread whenever the track or the play state moves.
///
/// A session with no bus gets a watcher that does nothing rather than an
/// error: the rest of AugaLens has no reason to care.
pub fn watch(
    on_change: impl Fn(NowPlaying) + 'static,
    enabled: bool,
    player: Option<String>,
) -> Watcher {
    let flag = Arc::new(AtomicBool::new(enabled));
    let wanted = Arc::new(Mutex::new(player));
    let last: Arc<Mutex<Option<NowPlaying>>> = Arc::new(Mutex::new(None));
    let on_change: Arc<dyn Fn(NowPlaying)> = Arc::new(on_change);
    let connection = session();

    // What is playing when the daemon starts is noted, not drawn: a session
    // that already has a track on should not flash a card for it.  This is the
    // media watcher's half of what the brightness and volume watchers do with
    // their first reading.
    if let Some(connection) = &connection
        && enabled
        && let Ok(mut last) = last.lock()
    {
        let preferred = wanted.lock().ok().and_then(|player| player.clone());

        *last = current_on(connection, preferred.as_deref());
    }

    let subscription = connection.map(|connection| {
        let flag = Arc::clone(&flag);
        let wanted = Arc::clone(&wanted);
        let last = Arc::clone(&last);
        let on_change = Arc::clone(&on_change);

        connection.subscribe_to_signal(
            // Any player's sender: which players exist is the bus's business,
            // and one that starts while the daemon runs is a player too.
            None,
            Some(PROPERTIES_INTERFACE),
            Some("PropertiesChanged"),
            Some(OBJECT_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if !flag.load(Ordering::Relaxed) {
                    return;
                }

                let preferred = wanted.lock().ok().and_then(|player| player.clone());
                let Some(now) = current_on(signal.connection, preferred.as_deref()) else {
                    return;
                };

                let changed = match last.lock() {
                    Ok(mut last) => {
                        if last.as_ref() == Some(&now) {
                            false
                        } else {
                            let first = last.is_none();

                            *last = Some(now.clone());

                            // The first reading is noted, not drawn, the way
                            // the brightness and volume watchers start.
                            !first
                        }
                    }
                    Err(_) => false,
                };

                if changed {
                    on_change(now);
                }
            },
        )
    });

    Watcher {
        enabled: flag,
        player: wanted,
        last,
        _subscription: subscription,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use gtk4::glib::{self, prelude::ToVariant};

    use super::{Playback, player_name, properties_to_now_playing};

    fn properties(entries: &[(&str, glib::Variant)]) -> HashMap<String, glib::Variant> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn a_play_state_reads_from_the_three_mpris_words() {
        assert_eq!(Playback::parse("Playing"), Playback::Playing);
        assert_eq!(Playback::parse("Paused"), Playback::Paused);
        assert_eq!(Playback::parse("Stopped"), Playback::Stopped);
        // Anything else is no state this build knows, and says so rather than
        // claiming the music is playing.
        assert_eq!(Playback::parse("Buffering"), Playback::Stopped);
        assert_eq!(Playback::parse(""), Playback::Stopped);
        assert_eq!(Playback::Playing.name(), "playing");
        assert_eq!(Playback::Paused.name(), "paused");
        assert_eq!(Playback::Stopped.name(), "stopped");
    }

    #[test]
    fn a_player_is_named_without_the_prefix_it_owns() {
        assert_eq!(player_name("org.mpris.MediaPlayer2.spotify"), "spotify");
        assert_eq!(
            player_name("org.mpris.MediaPlayer2.firefox.instance_1_42"),
            "firefox.instance_1_42"
        );
        assert_eq!(player_name("spotify"), "spotify");
    }

    #[test]
    fn the_metadata_of_a_track_becomes_what_the_card_says() {
        let metadata = properties(&[
            ("xesam:title", "Bohemian Rhapsody".to_variant()),
            ("xesam:artist", vec!["Queen".to_owned()].to_variant()),
            ("xesam:album", "A Night at the Opera".to_variant()),
            // A player says a good deal more than the card shows, and the rest
            // of it is not this program's business.
            (
                "mpris:trackid",
                "/org/mpris/MediaPlayer2/Track/1".to_variant(),
            ),
            ("mpris:length", 5_550_000i64.to_variant()),
        ]);
        let now = properties_to_now_playing(
            "org.mpris.MediaPlayer2.spotify",
            &properties(&[
                ("PlaybackStatus", "Playing".to_variant()),
                ("Metadata", metadata.to_variant()),
            ]),
        )
        .expect("a track");

        assert_eq!(now.player, "spotify");
        assert_eq!(now.title, "Bohemian Rhapsody");
        assert_eq!(now.artists, vec!["Queen".to_owned()]);
        assert_eq!(now.playback, Playback::Playing);
        assert_eq!(now.detail(), "Queen — A Night at the Opera");
    }

    #[test]
    fn a_track_that_names_no_artist_falls_back_to_its_album_and_then_its_player() {
        let album_only = properties_to_now_playing(
            "org.mpris.MediaPlayer2.vlc",
            &properties(&[
                ("PlaybackStatus", "Paused".to_variant()),
                (
                    "Metadata",
                    properties(&[
                        ("xesam:title", "Untitled".to_variant()),
                        ("xesam:album", "Field Recordings".to_variant()),
                    ])
                    .to_variant(),
                ),
            ]),
        )
        .expect("a track");
        let title_only = properties_to_now_playing(
            "org.mpris.MediaPlayer2.vlc",
            &properties(&[(
                "Metadata",
                properties(&[("xesam:title", "Untitled".to_variant())]).to_variant(),
            )]),
        )
        .expect("a track");

        assert_eq!(album_only.detail(), "Field Recordings");
        assert_eq!(album_only.playback, Playback::Paused);
        assert_eq!(title_only.detail(), "vlc");
        // A player that says nothing about its state is not playing as far as
        // the card is concerned.
        assert_eq!(title_only.playback, Playback::Stopped);
    }

    #[test]
    fn a_player_with_no_title_has_no_card_to_draw() {
        assert!(
            properties_to_now_playing(
                "org.mpris.MediaPlayer2.vlc",
                &properties(&[("PlaybackStatus", "Playing".to_variant())]),
            )
            .is_none()
        );
        assert!(
            properties_to_now_playing(
                "org.mpris.MediaPlayer2.vlc",
                &properties(&[(
                    "Metadata",
                    properties(&[("mpris:trackid", "/track/1".to_variant())]).to_variant(),
                )]),
            )
            .is_none()
        );
        // A title that is only whitespace is no title at all.
        assert!(
            properties_to_now_playing(
                "org.mpris.MediaPlayer2.vlc",
                &properties(&[(
                    "Metadata",
                    properties(&[("xesam:title", "   ".to_variant())]).to_variant(),
                )]),
            )
            .is_none()
        );
    }

    #[test]
    fn several_artists_are_one_line() {
        let now = properties_to_now_playing(
            "org.mpris.MediaPlayer2.spotify",
            &properties(&[(
                "Metadata",
                properties(&[
                    ("xesam:title", "Under Pressure".to_variant()),
                    (
                        "xesam:artist",
                        vec!["Queen".to_owned(), "David Bowie".to_owned()].to_variant(),
                    ),
                ])
                .to_variant(),
            )]),
        )
        .expect("a track");

        assert_eq!(now.detail(), "Queen, David Bowie");
    }
}
