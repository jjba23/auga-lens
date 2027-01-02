// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The card a volume, brightness or media change asks for.
//!
//! A card in a corner: an icon, a level, the name of what moved, and gone after
//! a second or two.  The daemon watches the backlight and the default sink with
//! [`crate::levels`], and the session's MPRIS player with [`crate::media`], and
//! draws one when any of them moves; `auga-lens --osd volume 40` asks for one
//! from a keybinding that changed the level itself, the way a brightness key's
//! own script would, and `auga-lens --osd media` asks for the track that is
//! playing now.
//!
//! What the card says is plain data ([`Osd`], [`OsdKind`]) so it is testable
//! without a display; [`OsdSurface`] is the one window that draws it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
#[cfg(feature = "layer-shell")]
use gtk4_layer_shell::{KeyboardMode, LayerShell};

use crate::levels::{Kind, Level};
use crate::media::{NowPlaying, Playback};
use crate::settings::Settings;
use crate::surface;
use crate::{Position, SurfaceLayer};

/// The padding the generated stylesheet gives the card, in pixels.  The level
/// bar is sized from it before the window has been allocated once.
const OSD_PADDING: i32 = 18;

thread_local! {
    /// The process draws at most one card at a time: a held brightness key
    /// updates the card that is already there instead of stacking a new one.
    static CURRENT: RefCell<Option<OsdSurface>> = const { RefCell::new(None) };
}

/// What the card is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsdKind {
    Brightness,
    Volume,
    Microphone,
    Backlight,
    /// What the session's player is doing.  The state is the one the card
    /// shows when nobody named a track: a bare `--osd media` asks the bus what
    /// is playing and takes the state from the answer instead.
    Media(Playback),
    /// Any other word: the card shows a monogram of it.
    Generic(String),
}

impl OsdKind {
    /// The names people actually type are accepted (`sound` for volume, `mic`
    /// for microphone), and anything else becomes a card of its own rather
    /// than an error: a script that shows a "Recording" card is not asking for
    /// a permission slip.
    pub fn parse(text: &str) -> Self {
        let trimmed = text.trim();
        let normalised = trimmed.to_lowercase().replace([' ', '_'], "-");

        match normalised.as_str() {
            "brightness" | "bright" | "display-brightness" => Self::Brightness,
            "volume" | "sound" | "audio" | "speaker" => Self::Volume,
            "microphone" | "mic" | "input" => Self::Microphone,
            "backlight" | "keyboard-backlight" | "kbd-backlight" | "keyboard" => Self::Backlight,
            "media" | "mpris" | "music" | "song" | "track" | "now-playing" | "nowplaying" => {
                Self::Media(Playback::Stopped)
            }
            "" => Self::Generic("OSD".to_owned()),
            _ => Self::Generic(capitalised(trimmed)),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::Brightness => "brightness".to_owned(),
            Self::Volume => "volume".to_owned(),
            Self::Microphone => "microphone".to_owned(),
            Self::Backlight => "backlight".to_owned(),
            Self::Media(_) => "media".to_owned(),
            Self::Generic(name) => name.clone(),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Brightness => "Brightness",
            Self::Volume => "Volume",
            Self::Microphone => "Microphone",
            Self::Backlight => "Keyboard backlight",
            Self::Media(_) => "Now Playing",
            Self::Generic(name) => name,
        }
    }
}

/// One card, as the daemon or a keybinding asks for it: what it is about, the
/// level it shows, a line of detail and whether the thing is muted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osd {
    pub kind: OsdKind,
    pub value: Option<u8>,
    /// Where a level would go, for a card the level is a piece of text: the
    /// title of the track a player is on.
    pub text: Option<String>,
    pub detail: Option<String>,
    pub muted: bool,
    pub icon: Option<String>,
}

impl Osd {
    pub fn new(kind: OsdKind) -> Self {
        Self {
            kind,
            value: None,
            text: None,
            detail: None,
            muted: false,
            icon: None,
        }
    }

    /// A card for a word of your own: `Osd::generic("Recording")` is the same
    /// request as `auga-lens --osd recording 0`.
    pub fn generic(label: &str) -> Self {
        Self::new(OsdKind::parse(label))
    }

    /// Add a level.  A value outside 0–100 is brought to the nearest end of
    /// the scale: a card that cannot be drawn is worse than one off by a
    /// percent.
    pub fn with_value(mut self, value: i32) -> Self {
        self.value = Some(value.clamp(0, 100) as u8);

        self
    }

    pub fn with_detail(mut self, detail: &str) -> Self {
        let detail = detail.trim();

        if !detail.is_empty() {
            self.detail = Some(detail.to_owned());
        }

        self
    }

    /// Add the text that stands where a level would: the title of a track.
    pub fn with_text(mut self, text: &str) -> Self {
        let text = text.trim();

        if !text.is_empty() {
            self.text = Some(text.to_owned());
        }

        self
    }

    /// The card for the track a player is on: the play state as its icon, the
    /// title in the big line, the artists and album under the name.
    pub fn from_now_playing(now: &NowPlaying) -> Self {
        Self::new(OsdKind::Media(now.playback))
            .with_text(&now.title)
            .with_detail(&now.detail())
    }

    pub fn with_icon(mut self, icon: &str) -> Self {
        let icon = icon.trim();

        if !icon.is_empty() {
            self.icon = Some(icon.to_owned());
        }

        self
    }

    pub fn mute(mut self) -> Self {
        self.muted = true;

        self
    }

    /// The card for a reading the watcher just saw.
    pub fn from_level(kind: Kind, level: Level) -> Self {
        match kind {
            Kind::Brightness => Self::new(OsdKind::Brightness).with_value(i32::from(level.value)),
            Kind::Volume => {
                let card = Self::new(OsdKind::Volume).with_value(i32::from(level.value));

                if level.muted { card.mute() } else { card }
            }
        }
    }

    /// The word the card shows where a level would be.  A muted volume says
    /// "Muted"; a kind with no mute at all says nothing; a card that carries
    /// text of its own — the title of a track — says that.
    pub fn value_text(&self) -> Option<String> {
        if self.muted {
            return match self.kind {
                OsdKind::Volume | OsdKind::Microphone => Some("Muted".to_owned()),
                _ => self.text.clone(),
            };
        }

        match &self.text {
            Some(text) => Some(text.clone()),
            None => self.value.map(|value| format!("{}%", value.min(100))),
        }
    }

    /// How much of the level bar is filled.  A muted card shows no bar: the
    /// word already says everything an empty bar would.
    pub fn level(&self) -> Option<f64> {
        if self.muted {
            return None;
        }

        self.value.map(|value| f64::from(value.min(100)) / 100.0)
    }

    /// The picture the card shows, by icon theme name or as a path; `None`
    /// asks for a monogram of the label.
    pub fn icon_name(&self) -> Option<String> {
        if let Some(icon) = self.icon.as_deref().filter(|icon| !icon.is_empty()) {
            return Some(icon.to_owned());
        }

        let level = self.value.unwrap_or(100);

        let name = match &self.kind {
            OsdKind::Generic(_) => return None,
            // The icon is the play state: a track that is playing wears the
            // play triangle, a paused one the pause bars.
            OsdKind::Media(playback) => match playback {
                Playback::Playing => "media-playback-start-symbolic",
                Playback::Paused => "media-playback-pause-symbolic",
                Playback::Stopped => "media-playback-stop-symbolic",
            },
            OsdKind::Brightness => "display-brightness-symbolic",
            OsdKind::Volume => match (self.muted, level) {
                (true, _) | (false, 0) => "audio-volume-muted-symbolic",
                (false, 1..=33) => "audio-volume-low-symbolic",
                (false, 34..=66) => "audio-volume-medium-symbolic",
                (false, _) => "audio-volume-high-symbolic",
            },
            OsdKind::Microphone => match (self.muted, level) {
                (true, _) | (false, 0) => "microphone-sensitivity-muted-symbolic",
                (false, 1..=33) => "microphone-sensitivity-low-symbolic",
                (false, 34..=66) => "microphone-sensitivity-medium-symbolic",
                (false, _) => "microphone-sensitivity-high-symbolic",
            },
            OsdKind::Backlight => "keyboard-brightness-symbolic",
        };

        Some(name.to_owned())
    }
}

/// A card from the pieces the command line carries: the kind word, a level
/// (`-1` for none), a detail and whether it is muted.
pub fn from_parts(kind: &str, value: i32, detail: &str, muted: bool) -> Osd {
    let mut osd = Osd::new(OsdKind::parse(kind)).with_detail(detail);

    if value >= 0 {
        osd = osd.with_value(value);
    }

    if muted {
        osd = osd.mute();
    }

    osd
}

/// Ask the process for a card.  Answer whether one was drawn: a session with
/// `#:osd? #f`, or a process that never created the surface, says no.
pub fn show(osd: Osd) -> bool {
    OsdSurface::current().is_some_and(|surface| surface.present(&osd))
}

/// The one OSD window in this process.
#[derive(Clone)]
pub struct OsdSurface {
    inner: Rc<RefCell<State>>,
}

struct State {
    window: gtk::ApplicationWindow,
    card: gtk::Box,
    icon: gtk::CenterBox,
    value: gtk::Label,
    track: gtk::Box,
    fill: gtk::Box,
    label: gtk::Label,
    detail: gtk::Label,
    /// The timer that takes the card away again.
    source: Option<glib::SourceId>,
    enabled: bool,
    timeout_ms: i32,
    size: i32,
    position: Position,
    margin: i32,
    top_margin: i32,
    layer: SurfaceLayer,
    output: Option<String>,
    /// The player a bare `--osd media` asks, when the settings name one.
    media_player: Option<String>,
    /// The monitor the surface was last placed on: `set_monitor` remaps a
    /// mapped surface, so it is only called when this is not the one resolved.
    monitor: Option<gdk::Monitor>,
    layered: bool,
    /// What the card is showing, so a settings reload can repaint it.
    painted: Option<Osd>,
}

impl OsdSurface {
    /// Build the window, hidden.  A card is drawn on the monitor, in the layer
    /// and with the margins the settings name.
    pub fn new(application: &gtk::Application, settings: &Settings) -> Self {
        let window = surface::window(application, "osd", "AugaLens OSD");
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 7);
        let icon = gtk::CenterBox::new();
        let value = gtk::Label::new(None);
        let track = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let fill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let label = gtk::Label::new(None);
        let detail = gtk::Label::new(None);

        card.add_css_class("auga-lens-card");
        card.add_css_class("auga-lens-osd");

        content.set_halign(gtk::Align::Center);
        content.set_valign(gtk::Align::Center);

        icon.add_css_class("auga-lens-osd-icon");
        icon.set_halign(gtk::Align::Center);
        icon.set_valign(gtk::Align::Center);

        value.add_css_class("auga-lens-osd-value");
        value.set_halign(gtk::Align::Center);
        // A level is two characters; a track title is not, and a card that
        // grew to fit whatever a player called its song would leave the corner
        // it was anchored to.
        value.set_ellipsize(gtk::pango::EllipsizeMode::End);
        value.set_max_width_chars(22);

        track.add_css_class("auga-lens-osd-bar");
        track.set_hexpand(true);
        fill.add_css_class("auga-lens-osd-bar-fill");
        fill.set_halign(gtk::Align::Start);
        fill.set_valign(gtk::Align::Fill);
        track.append(&fill);

        label.add_css_class("auga-lens-osd-label");
        label.set_halign(gtk::Align::Center);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(18);

        detail.add_css_class("auga-lens-osd-detail");
        detail.set_halign(gtk::Align::Center);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        detail.set_max_width_chars(26);
        detail.set_visible(false);

        content.append(&icon);
        content.append(&value);
        content.append(&track);
        content.append(&label);
        content.append(&detail);
        card.append(&content);

        // The card sits in a frame: with `#:shadow?` the frame is the room
        // the soft shadow falls into, and without it the frame is nothing.
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);

        frame.add_css_class("auga-lens-frame");
        frame.append(&card);
        window.set_child(Some(&frame));

        let layered = crate::layer_shell_available();

        window.set_resizable(false);

        if layered {
            #[cfg(feature = "layer-shell")]
            {
                window.init_layer_shell();
                window.set_namespace(Some("auga-lens-osd"));
                window.set_exclusive_zone(0);
                // A card is feedback, not a window: it never takes the keyboard
                // away from what you were doing.
                window.set_keyboard_mode(KeyboardMode::None);
            }
        } else {
            window.set_default_size(settings.osd_size, 110);
        }

        let surface = Self {
            inner: Rc::new(RefCell::new(State {
                window,
                card,
                icon,
                value,
                track,
                fill,
                label,
                detail,
                source: None,
                enabled: settings.osd,
                timeout_ms: settings.osd_timeout,
                size: settings.osd_size,
                position: settings.osd_position,
                margin: settings.margin,
                top_margin: settings.top_margin,
                layer: settings.layer,
                output: settings.output.clone(),
                media_player: settings.media_player.clone(),
                monitor: None,
                layered,
                painted: None,
            })),
        };

        surface.apply_settings(settings);

        // A layer surface has to be mapped once before it can be anchored and
        // mapped again later; every AugaLens surface is presented hidden for
        // exactly that reason.
        let window = surface.inner.borrow().window.clone();

        window.present();
        window.set_visible(false);

        surface
    }

    pub fn current() -> Option<Self> {
        CURRENT.with(|current| current.borrow().clone())
    }

    pub fn install(surface: Option<Self>) {
        CURRENT.with(|current| *current.borrow_mut() = surface);
    }

    /// Whether the card is on screen right now.
    pub fn is_visible(&self) -> bool {
        self.inner.borrow().window.is_visible()
    }

    /// Place the surface again: what a monitor connected, gone or changed
    /// means for a card that is already built.  The monitor is set again even
    /// when it is the same object, because a resolution change does not
    /// replace the monitor: remapping is what makes the compositor arrange the
    /// surface against the output as it is now.
    pub fn reposition(&self) {
        self.place(true);
    }

    /// Apply everything a settings file decides about the card: whether it is
    /// drawn at all, how big and how long it lives, and where it sits.
    pub fn apply_settings(&self, settings: &Settings) {
        let painted = {
            let mut state = self.inner.borrow_mut();
            let size = settings.osd_size;

            state.enabled = settings.osd;
            state.timeout_ms = settings.osd_timeout;
            state.size = size;
            state.position = settings.osd_position;
            state.margin = settings.margin;
            state.top_margin = settings.top_margin;
            state.layer = settings.layer;
            state.output = settings.output.clone();
            state.media_player = settings.media_player.clone();

            state.card.set_size_request(size, -1);
            state
                .track
                .set_size_request((size - 2 * OSD_PADDING).max(48), -1);
            state
                .icon
                .set_size_request((size / 4).max(28), (size / 4).max(28));
            state.painted.clone()
        };

        self.place(false);

        // A reload while a card is on screen repaints it at the new size, so
        // the card that is up is always the card the settings describe.
        if let Some(osd) = painted {
            self.paint(&osd);
        }
    }

    /// Show `osd`, replace whatever the card was saying, and start the clock
    /// that takes it away.
    pub fn present(&self, osd: &Osd) -> bool {
        let (window, card, enabled) = {
            let state = self.inner.borrow();

            (state.window.clone(), state.card.clone(), state.enabled)
        };

        if !enabled {
            return false;
        }

        self.paint(&self.resolve(osd));
        self.restart();

        // Re-adding the class is what restarts the fade: a held brightness key
        // updates the same card, and only a card that was away fades in.
        card.remove_css_class("auga-lens-new");
        card.add_css_class("auga-lens-new");
        window.set_visible(true);

        true
    }

    /// The card as it is drawn.  A media card that names nothing but its kind —
    /// `auga-lens --osd media` — asks the session's player what is on, so the
    /// card says what is playing now; one the watcher built already carries the
    /// track and is its own answer.
    fn resolve(&self, osd: &Osd) -> Osd {
        if !matches!(osd.kind, OsdKind::Media(_)) || osd.text.is_some() || osd.detail.is_some() {
            return osd.clone();
        }

        let preferred = self.inner.borrow().media_player.clone();

        match crate::media::current(preferred.as_deref()) {
            Some(now) => Osd::from_now_playing(&now),
            None => osd.clone().with_detail("Nothing playing"),
        }
    }

    pub fn hide(&self) {
        let (window, source) = {
            let mut state = self.inner.borrow_mut();

            (state.window.clone(), state.source.take())
        };

        if let Some(source) = source {
            crate::remove_source(source);
        }

        window.set_visible(false);
    }

    fn paint(&self, osd: &Osd) {
        let (icon_holder, value, track, fill, label, detail, card, size) = {
            let mut state = self.inner.borrow_mut();

            state.painted = Some(osd.clone());

            (
                state.icon.clone(),
                state.value.clone(),
                state.track.clone(),
                state.fill.clone(),
                state.label.clone(),
                state.detail.clone(),
                state.card.clone(),
                state.size,
            )
        };
        let pixel = (size / 4).max(24);
        let picture: gtk::Widget = match osd.icon_name() {
            Some(icon) => picture(&icon, pixel).upcast(),
            None => monogram(osd.kind.label(), pixel).upcast(),
        };

        icon_holder.set_center_widget(Some(&picture));

        match osd.value_text() {
            Some(text) => {
                value.set_text(&text);
                value.set_visible(true);
            }
            None => value.set_visible(false),
        }

        match osd.level() {
            Some(fraction) => {
                let width = match track.width() {
                    0 => (size - 2 * OSD_PADDING).max(48),
                    width => width,
                };

                fill.set_size_request((f64::from(width) * fraction).round() as i32, -1);
                track.set_visible(true);
            }
            None => track.set_visible(false),
        }

        label.set_text(osd.kind.label());

        match osd.detail.as_deref() {
            Some(detail_text) => {
                detail.set_text(detail_text);
                detail.set_visible(true);
            }
            None => detail.set_visible(false),
        }

        if osd.muted {
            card.add_css_class("muted");
        } else {
            card.remove_css_class("muted");
        }

        // A now-playing card is drawn without a level bar, and the stylesheet
        // gives its icon the accent so the play state is the card's colour.
        if matches!(osd.kind, OsdKind::Media(_)) {
            card.add_css_class("auga-lens-osd-media");
        } else {
            card.remove_css_class("auga-lens-osd-media");
        }
    }

    fn restart(&self) {
        let timeout = {
            let mut state = self.inner.borrow_mut();
            let previous = state.source.take();

            if let Some(source) = previous {
                crate::remove_source(source);
            }

            state.timeout_ms
        };

        if timeout <= 0 {
            return;
        }

        // The clock starts when the frame this card just asked for has been
        // painted: an idle source runs after the redraw, so a moment that kept
        // the loop busy — the first start of a fresh session waiting on the
        // portal, say — cannot eat the card's whole lifetime before its first
        // frame is on screen.
        let weak = Rc::downgrade(&self.inner);
        let pending = glib::idle_add_local_once(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let surface = OsdSurface { inner };
            let timeout = surface.inner.borrow().timeout_ms;

            if timeout <= 0 {
                surface.inner.borrow_mut().source = None;

                return;
            }

            let weak = Rc::downgrade(&surface.inner);
            let source =
                glib::timeout_add_local_once(Duration::from_millis(timeout as u64), move || {
                    if let Some(inner) = weak.upgrade() {
                        let surface = OsdSurface { inner };

                        // This source is the one that just fired; forgetting
                        // it before hiding is what keeps the removal a no-op.
                        surface.inner.borrow_mut().source = None;
                        surface.hide();
                        // A one-shot `auga-lens --osd volume 40` exits when its
                        // card is gone; the resident daemon's hook does
                        // nothing.
                        crate::idle();
                    }
                });

            surface.inner.borrow_mut().source = Some(source);
        });

        self.inner.borrow_mut().source = Some(pending);
    }

    fn place(&self, force: bool) {
        let (layered, window, position, margin, top_margin, layer, output) = {
            let state = self.inner.borrow();

            (
                state.layered,
                state.window.clone(),
                state.position,
                state.margin,
                state.top_margin,
                state.layer,
                state.output.clone(),
            )
        };

        if !layered {
            return;
        }

        #[cfg(feature = "layer-shell")]
        {
            let monitor = surface::monitor_for(output.as_deref());
            let changed = {
                let mut state = self.inner.borrow_mut();
                let changed = state.monitor != monitor;

                if changed {
                    state.monitor = monitor.clone();
                }

                changed
            };

            window.set_layer(surface::layer_of(layer));

            // `set_monitor` remaps a surface that is already mapped, so a
            // settings reload only calls it when the monitor changed; a
            // monitor event forces it, since a resolution change keeps the
            // same monitor object.
            if changed || force {
                window.set_monitor(monitor.as_ref());
            }

            surface::place(&window, position, margin, top_margin);
        }

        #[cfg(not(feature = "layer-shell"))]
        {
            let _ = (window, position, margin, top_margin, layer, output, force);
            // The monitor is a placement detail of layer shell; the field is
            // still read so a build without it does not carry a dead one.
            let _ = self.inner.borrow().monitor.is_some();
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            crate::remove_source(source);
        }

        self.window.destroy();
    }
}

/// One icon for the card: a theme name, a path, or a `file://` URI.  A name
/// the theme does not have paints nothing rather than a broken-image glyph.
fn picture(icon: &str, pixel: i32) -> gtk::Image {
    let image = if let Some(path) = icon
        .starts_with("file://")
        .then(|| gio::File::for_uri(icon).path())
        .flatten()
    {
        gtk::Image::from_file(path)
    } else if std::path::Path::new(icon).is_absolute() {
        gtk::Image::from_file(icon)
    } else {
        gtk::Image::from_icon_name(icon)
    };

    image.set_pixel_size(pixel);

    image
}

/// The letter a card nobody chose an icon for shows.
fn monogram(label: &str, pixel: i32) -> gtk::Label {
    let letter = label
        .chars()
        .find(|character| !character.is_whitespace())
        .map(|character| character.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_owned());
    let label = gtk::Label::new(None);

    label.add_css_class("auga-lens-osd-monogram");
    label.set_markup(&format!(
        "<span size=\"{}\">{}</span>",
        (f64::from(pixel) * 1.1 * 1024.0) as i32,
        glib::markup_escape_text(&letter)
    ));
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);

    label
}

fn capitalised(text: &str) -> String {
    let mut characters = text.chars();

    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => "OSD".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Osd, OsdKind, from_parts};
    use crate::levels::{Kind, Level};
    use crate::media::{NowPlaying, Playback};

    #[test]
    fn a_kind_reads_the_names_people_write() {
        for text in ["brightness", "Bright", "display-brightness"] {
            assert_eq!(OsdKind::parse(text), OsdKind::Brightness);
        }

        for text in ["volume", "sound", "Audio", "speaker"] {
            assert_eq!(OsdKind::parse(text), OsdKind::Volume);
        }

        assert_eq!(OsdKind::parse("mic"), OsdKind::Microphone);
        assert_eq!(OsdKind::parse("keyboard"), OsdKind::Backlight);
        assert_eq!(
            OsdKind::parse("recording"),
            OsdKind::Generic("Recording".to_owned())
        );
        assert_eq!(OsdKind::parse(""), OsdKind::Generic("OSD".to_owned()));
    }

    #[test]
    fn a_media_card_says_the_state_the_track_and_what_it_is() {
        for text in ["media", "MPRIS", "now playing", "track", "song"] {
            assert_eq!(OsdKind::parse(text), OsdKind::Media(Playback::Stopped));
        }
        // The kind has one name however it was written, so a card asked for on
        // the command line and a card forwarded over the control interface are
        // the same card.
        assert_eq!(OsdKind::Media(Playback::Playing).name(), "media");
        assert_eq!(OsdKind::Media(Playback::Playing).label(), "Now Playing");

        let now = NowPlaying {
            player: "spotify".to_owned(),
            title: "Bohemian Rhapsody".to_owned(),
            artists: vec!["Queen".to_owned()],
            album: Some("A Night at the Opera".to_owned()),
            playback: Playback::Playing,
        };
        let card = Osd::from_now_playing(&now);

        assert_eq!(card.kind, OsdKind::Media(Playback::Playing));
        assert_eq!(card.value_text().as_deref(), Some("Bohemian Rhapsody"));
        assert_eq!(card.detail.as_deref(), Some("Queen — A Night at the Opera"));
        // A track has no level: no bar, and nothing where a percentage goes.
        assert_eq!(card.level(), None);
        assert_eq!(card.value, None);
        assert_eq!(
            card.icon_name().as_deref(),
            Some("media-playback-start-symbolic")
        );

        let paused = Osd::from_now_playing(&NowPlaying {
            playback: Playback::Paused,
            ..now.clone()
        });

        assert_eq!(
            paused.icon_name().as_deref(),
            Some("media-playback-pause-symbolic")
        );
        // The title wins over a level even if a card was given both.
        assert_eq!(
            card.clone().with_value(40).value_text().as_deref(),
            Some("Bohemian Rhapsody")
        );
    }

    #[test]
    fn a_card_says_the_level_the_name_and_whether_it_is_muted() {
        let volume = Osd::new(OsdKind::Volume).with_value(40);

        assert_eq!(volume.value_text().as_deref(), Some("40%"));
        assert_eq!(volume.level(), Some(0.4));
        assert_eq!(
            volume.icon_name().as_deref(),
            Some("audio-volume-medium-symbolic")
        );

        let muted = volume.clone().mute();

        assert_eq!(muted.value_text().as_deref(), Some("Muted"));
        assert_eq!(muted.level(), None);
        assert_eq!(
            muted.icon_name().as_deref(),
            Some("audio-volume-muted-symbolic")
        );

        let brightness = Osd::new(OsdKind::Brightness).with_value(71);

        assert_eq!(brightness.value_text().as_deref(), Some("71%"));
        assert_eq!(
            brightness.icon_name().as_deref(),
            Some("display-brightness-symbolic")
        );

        let generic = Osd::generic("Recording").with_value(120);

        assert_eq!(generic.value_text().as_deref(), Some("100%"));
        assert_eq!(generic.icon_name(), None);
    }

    #[test]
    fn a_card_comes_from_the_pieces_a_command_line_carries() {
        assert_eq!(
            from_parts("volume", 40, "", false),
            Osd::new(OsdKind::Volume).with_value(40)
        );
        assert_eq!(
            from_parts("microphone", 0, "", true),
            Osd::new(OsdKind::Microphone).with_value(0).mute()
        );
        assert_eq!(
            from_parts("brightness", 10, "eDP-1", false),
            Osd::new(OsdKind::Brightness)
                .with_value(10)
                .with_detail("eDP-1")
        );
        assert_eq!(from_parts("dnd", -1, "", false), Osd::generic("dnd"));
    }

    #[test]
    fn a_watcher_s_reading_becomes_the_card_a_volume_change_asks_for() {
        assert_eq!(
            Osd::from_level(
                Kind::Volume,
                Level {
                    value: 30,
                    muted: true
                }
            ),
            Osd::new(OsdKind::Volume).with_value(30).mute()
        );
        assert_eq!(
            Osd::from_level(
                Kind::Brightness,
                Level {
                    value: 80,
                    muted: false
                }
            ),
            Osd::new(OsdKind::Brightness).with_value(80)
        );
    }
}
