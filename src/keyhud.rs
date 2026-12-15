// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The keys being pressed, drawn as pills where the audience can read them.
//!
//! For a presentation the question is "what did they just press?" — and a
//! pointer alone does not answer it.  The HUD shows the modifiers held, in the
//! order a person reads them, then the keys still down in the order they went
//! down: `Ctrl Shift A`.  A quick tap is shown for the configured timeout after
//! the last release, so a key that went down and up between two frames is not
//! invisible.
//!
//! The keyboard is read by [`crate::keys`]; this module is the surface that
//! draws what it reports.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
#[cfg(feature = "layer-shell")]
use gtk4_layer_shell::{KeyboardMode, LayerShell};

use crate::keys::{Action, KeyEvent, KeyHudState};
use crate::settings::Settings;
use crate::surface;
use crate::{Position, SurfaceLayer};

thread_local! {
    /// The one key HUD this process draws.
    static CURRENT: RefCell<Option<KeyHudSurface>> = const { RefCell::new(None) };
}

/// The key HUD, or `None` in a process that never created one.
pub fn handle(event: KeyEvent) -> bool {
    KeyHudSurface::current().is_some_and(|surface| surface.handle(event))
}

/// Whether the HUD is showing anything right now.
pub fn is_visible() -> bool {
    KeyHudSurface::current().is_some_and(|surface| surface.inner.borrow().window.is_visible())
}

#[derive(Clone)]
pub struct KeyHudSurface {
    inner: Rc<RefCell<State>>,
}

struct State {
    window: gtk::ApplicationWindow,
    row: gtk::Box,
    state: KeyHudState,
    /// The timer that takes the HUD away after the last release.
    source: Option<glib::SourceId>,
    enabled: bool,
    timeout_ms: i32,
    position: Position,
    margin: i32,
    top_margin: i32,
    layer: SurfaceLayer,
    output: Option<String>,
    /// The monitor the surface was last placed on: `set_monitor` remaps a
    /// mapped surface, so it is only called when this is not the one resolved.
    monitor: Option<gdk::Monitor>,
    layered: bool,
}

impl KeyHudSurface {
    /// Build the window, hidden.  The key HUD is drawn on the monitor, in the
    /// layer and with the margins the settings name.
    pub fn new(application: &gtk::Application, settings: &Settings) -> Self {
        let window = surface::window(application, "keyhud", "AugaLens key HUD");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);

        row.set_halign(gtk::Align::Center);
        row.set_valign(gtk::Align::Center);

        let card = gtk::Box::new(gtk::Orientation::Horizontal, 0);

        card.add_css_class("auga-lens-card");
        card.add_css_class("auga-lens-keyhud");
        card.append(&row);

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
                window.set_namespace(Some("auga-lens-keyhud"));
                window.set_exclusive_zone(0);
                // The HUD is feedback: it never takes the keyboard away from
                // what you were typing into.
                window.set_keyboard_mode(KeyboardMode::None);
            }
        }

        let surface = Self {
            inner: Rc::new(RefCell::new(State {
                window,
                row,
                state: KeyHudState::new(),
                source: None,
                enabled: settings.key_hud,
                timeout_ms: settings.key_hud_timeout,
                position: settings.key_hud_position,
                margin: settings.margin,
                top_margin: settings.top_margin,
                layer: settings.layer,
                output: settings.output.clone(),
                monitor: None,
                layered,
            })),
        };

        surface.apply_settings(settings);

        // A layer surface has to be mapped once before it can be anchored and
        // mapped again later.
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

    /// Place the surface again: what a monitor connected, gone or changed
    /// means for a card that is already built.  The monitor is set again even
    /// when it is the same object, because a resolution change does not
    /// replace the monitor: remapping is what makes the compositor arrange the
    /// surface against the output as it is now.
    pub fn reposition(&self) {
        self.place(true);
    }

    /// Apply everything a settings file decides about the HUD.
    pub fn apply_settings(&self, settings: &Settings) {
        {
            let mut state = self.inner.borrow_mut();

            state.enabled = settings.key_hud;
            state.timeout_ms = settings.key_hud_timeout;
            state.position = settings.key_hud_position;
            state.margin = settings.margin;
            state.top_margin = settings.top_margin;
            state.layer = settings.layer;
            state.output = settings.output.clone();
        }

        self.place(false);

        // A reload that turns the HUD off also takes a HUD that is up away.
        if !settings.key_hud {
            self.hide();
        }
    }

    /// One key event.  Answer whether the HUD changed: a key that was already
    /// down (or an unknown code) changes nothing.
    pub fn handle(&self, event: KeyEvent) -> bool {
        let (enabled, changed, empty) = {
            let mut state = self.inner.borrow_mut();

            if !state.enabled {
                return false;
            }

            let changed = match event.action {
                Action::Press => state.state.press(event.code),
                Action::Release => state.state.release(event.code),
            };

            (true, changed, state.state.is_empty())
        };

        if !enabled || !changed {
            return false;
        }

        self.repaint();

        if empty {
            // The last key came up: keep the HUD for the configured moment so
            // a tap between two frames is still seen, then take it away.
            self.restart();
        } else {
            self.cancel();
            self.present();
        }

        true
    }

    fn repaint(&self) {
        let (row, labels) = {
            let state = self.inner.borrow();

            (state.row.clone(), state.state.labels())
        };

        while let Some(child) = row.first_child() {
            child.unparent();
        }

        for label in labels {
            let pill = gtk::Label::new(Some(&label));

            pill.add_css_class("auga-lens-key");

            if is_modifier_name(&label) {
                pill.add_css_class("auga-lens-key-mod");
            }

            row.append(&pill);
        }
    }

    fn present(&self) {
        let (window, visible) = {
            let state = self.inner.borrow();

            (state.window.clone(), state.window.is_visible())
        };

        if !visible {
            window.remove_css_class("auga-lens-new");
            window.add_css_class("auga-lens-new");
            window.set_visible(true);
        }
    }

    pub fn hide(&self) {
        let (window, source) = {
            let mut state = self.inner.borrow_mut();

            state.state.clear();

            (state.window.clone(), state.source.take())
        };

        if let Some(source) = source {
            crate::remove_source(source);
        }

        window.set_visible(false);
    }

    fn cancel(&self) {
        let source = self.inner.borrow_mut().source.take();

        if let Some(source) = source {
            crate::remove_source(source);
        }
    }

    fn restart(&self) {
        let timeout = {
            let mut state = self.inner.borrow_mut();

            if let Some(previous) = state.source.take() {
                crate::remove_source(previous);
            }

            state.timeout_ms
        };

        if timeout <= 0 {
            return;
        }

        let weak = Rc::downgrade(&self.inner);
        let source =
            glib::timeout_add_local_once(Duration::from_millis(timeout as u64), move || {
                if let Some(inner) = weak.upgrade() {
                    let surface = KeyHudSurface { inner };

                    surface.inner.borrow_mut().source = None;
                    surface.hide();
                    crate::idle();
                }
            });

        self.inner.borrow_mut().source = Some(source);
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
    }
}

/// A modifier is a name, never a key code: the labels came from
/// `KeyHudState`, which already reduced both copies of a modifier to one.
fn is_modifier_name(label: &str) -> bool {
    matches!(label, "Ctrl" | "Alt" | "Shift" | "Super")
}
