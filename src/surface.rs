// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The windows AugaLens draws, and where they sit.
//!
//! The OSD, the key HUD and the lens are the same kind of thing: an
//! undecorated window that is a layer surface when the session speaks
//! `wlr-layer-shell` and an ordinary window when it does not.  Creating one,
//! finding the monitor a settings file named, and turning "top-right" into the
//! edge anchors a layer surface wants are the same decisions for all three, so
//! they live here rather than in whichever module happens to be drawing.
//!
//! Monitors move under a program that is already running: a dock is plugged in,
//! a resolution or a scale changes, an output is turned off.  The display's
//! monitor model is watched here, so a surface can place itself again and a
//! capture can be taken again when the screens are no longer the screens they
//! were.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gdk;
use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;
#[cfg(feature = "layer-shell")]
use gtk4_layer_shell::{Edge, Layer, LayerShell};

use crate::widget_id;
#[cfg(feature = "layer-shell")]
use crate::{Position, SurfaceLayer};

/// One AugaLens surface: an undecorated window whose own fill is left to the theme
/// rules, with the widget name the generated stylesheet and a compositor's
/// layer rules both key off (`auga-lens-osd`, `auga-lens-keyhud`, `auga-lens-magnifier`).
pub(crate) fn window(
    application: &gtk::Application,
    name: &str,
    title: &str,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .title(title)
        .build();

    window.set_widget_name(&widget_id(name));
    window.add_css_class("auga-lens-surface");
    window.set_decorated(false);

    window
}

/// The monitor a settings file named, by connector (`eDP-1`, `HDMI-A-1`).
/// Nothing is answered for a name that is not there: a connector that vanished
/// with a dock is not a reason to draw nowhere.
pub(crate) fn monitor_for(output: Option<&str>) -> Option<gdk::Monitor> {
    let name = output?.trim();

    if name.is_empty() {
        return None;
    }

    let display = gdk::Display::default()?;
    let monitors = display.monitors();

    for index in 0..monitors.n_items() {
        let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() else {
            continue;
        };

        if monitor.connector().as_deref().map(str::trim) == Some(name) {
            return Some(monitor);
        }
    }

    None
}

/// The display's first monitor.
pub(crate) fn default_monitor() -> Option<gdk::Monitor> {
    gdk::Display::default()?
        .monitors()
        .item(0)
        .and_downcast::<gdk::Monitor>()
}

/// The monitor a surface should be on: the one `output` names when it is
/// connected, and the display's first monitor otherwise.
///
/// A card may leave the choice to the compositor (no monitor at all means "the
/// active output"), but a capture and the overlay that shows it have to agree
/// on one screen, so the interactive overlays resolve a monitor this way.
pub(crate) fn resolve_monitor(output: Option<&str>) -> Option<gdk::Monitor> {
    monitor_for(output).or_else(default_monitor)
}

/// The connector name of a monitor, when the compositor reports one.  This is
/// the name `grim -o`, `#:output` and a compositor's own rules use.
pub(crate) fn connector(monitor: Option<&gdk::Monitor>) -> Option<String> {
    monitor
        .and_then(|monitor| monitor.connector())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

// ---------------------------------------------------------------------------
// Watching the monitors
// ---------------------------------------------------------------------------

thread_local! {
    /// What to call when the display's monitors change.
    static MONITOR_HOOKS: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
    /// The monitor objects whose own signals are already connected.
    static CONNECTED_MONITORS: RefCell<Vec<gdk::Monitor>> = const { RefCell::new(Vec::new()) };
    /// The display's monitor model is connected once.
    static MODEL_CONNECTED: Cell<bool> = const { Cell::new(false) };
}

/// Ask for `hook` to be called whenever the display's monitors change: an
/// output connected or gone, or its geometry, scale or configuration changed.
///
/// A compositor may replace a monitor object when an output is reconfigured
/// and keep it when it is not, so the monitor model is watched for new ones and
/// every monitor in it is connected to its own signals.
pub(crate) fn watch_monitors(hook: impl Fn() + 'static) {
    MONITOR_HOOKS.with(|hooks| hooks.borrow_mut().push(Rc::new(hook)));

    let Some(display) = gdk::Display::default() else {
        return;
    };
    let monitors = display.monitors();

    if !MODEL_CONNECTED.replace(true) {
        monitors.connect_items_changed(|model, _, _, _| {
            connect_monitors(model);
            dispatch_monitors_changed();
        });
    }

    connect_monitors(&monitors);
}

fn connect_monitors(model: &gio::ListModel) {
    let current: Vec<gdk::Monitor> = (0..model.n_items())
        .filter_map(|index| model.item(index).and_downcast::<gdk::Monitor>())
        .collect();
    let fresh: Vec<gdk::Monitor> = current
        .iter()
        .filter(|monitor| {
            !CONNECTED_MONITORS.with(|known| known.borrow().iter().any(|seen| seen == *monitor))
        })
        .cloned()
        .collect();

    for monitor in fresh {
        monitor.connect_geometry_notify(|_| dispatch_monitors_changed());
        monitor.connect_scale_notify(|_| dispatch_monitors_changed());
        monitor.connect_scale_factor_notify(|_| dispatch_monitors_changed());
        monitor.connect_invalidate(|_| dispatch_monitors_changed());
    }

    CONNECTED_MONITORS.with(|known| *known.borrow_mut() = current);
}

fn dispatch_monitors_changed() {
    let hooks: Vec<Rc<dyn Fn()>> = MONITOR_HOOKS.with(|hooks| hooks.borrow().clone());

    for hook in hooks {
        hook();
    }
}

#[cfg(feature = "layer-shell")]
pub(crate) fn layer_of(layer: SurfaceLayer) -> Layer {
    match layer {
        SurfaceLayer::Background => Layer::Background,
        SurfaceLayer::Bottom => Layer::Bottom,
        SurfaceLayer::Top => Layer::Top,
        SurfaceLayer::Overlay => Layer::Overlay,
    }
}

/// The edge anchors and margins that put a surface where `position` says.  A
/// centred position anchors one horizontal edge and no other, which is how a
/// layer surface asks the compositor to centre it.  `top_margin` is the extra
/// gap a top-anchored surface keeps for whatever bar the session draws.
#[cfg(feature = "layer-shell")]
pub(crate) fn place(
    window: &gtk::ApplicationWindow,
    position: Position,
    margin: i32,
    top_margin: i32,
) {
    let top = position.is_top();
    let bar = if top { margin + top_margin } else { margin };

    window.set_anchor(Edge::Top, top);
    window.set_anchor(Edge::Bottom, !top);
    window.set_anchor(Edge::Left, position.is_left());
    window.set_anchor(Edge::Right, position.is_right());
    window.set_margin(Edge::Top, if top { bar } else { margin });
    window.set_margin(Edge::Bottom, if top { margin } else { bar });
    window.set_margin(Edge::Left, margin);
    window.set_margin(Edge::Right, margin);
}
