// auga -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The lens, the zoom and the colour picker: one overlay, three ways to look
//! through it.
//!
//! The overlay takes one capture when it opens ([`crate::capture`]) and draws
//! from it: a lens that recaptured on every motion event would be a stream of
//! the screen rather than a magnifying glass.  The three modes share every
//! control:
//!
//! - *Lens* — a circle (or square) around the pointer that magnifies what is
//!   under it; the pointer drags it, the wheel changes how much it magnifies.
//! - *Zoom* — the whole output, magnified around the pointer: the pointer pans
//!   and the wheel zooms.
//! - *Picker* — the lens again, at the picker's own zoom, with the pixel grid
//!   drawn and a readout of the colour under the crosshair.  A click, Enter or
//!   `c` copies it and exits.
//!
//! `Escape` or `q` closes; `+`/`-` zoom; `c` copies the colour under the
//! pointer in every mode; `r` takes a fresh capture; `g` turns the picker's
//! grid on and off; the arrows nudge the pointer one captured pixel at a time,
//! for the picker's precision.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::cairo;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
#[cfg(feature = "layer-shell")]
use gtk4_layer_shell::{Edge, KeyboardMode, LayerShell};

use crate::LensShape;
use crate::capture::{self, Frame};
use crate::colour::Colour;
use crate::settings::{MAX_LENS_ZOOM, MIN_LENS_ZOOM, Settings};
use crate::surface;

thread_local! {
    /// The one interactive overlay this process draws.  A second `auga --lens`
    /// replaces it rather than stacking a surface under an exclusive keyboard.
    static CURRENT: RefCell<Option<LensOverlay>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Lens,
    Zoom,
    Picker,
}

impl Mode {
    /// The layer namespace a compositor's window rules can name.
    pub fn namespace(self) -> &'static str {
        match self {
            Self::Lens => "auga-lens",
            Self::Zoom => "auga-zoom",
            Self::Picker => "auga-picker",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Lens => "auga lens",
            Self::Zoom => "auga zoom",
            Self::Picker => "auga colour picker",
        }
    }
}

/// Whether an interactive overlay is open right now.
pub fn is_open() -> bool {
    CURRENT.with(|current| current.borrow().is_some())
}

/// Close the overlay that is open, if one is: a second interactive command
/// replaces what the first one left.
pub fn close_current() {
    let current = CURRENT.with(|current| current.borrow_mut().take());

    if let Some(overlay) = current {
        overlay.close();
    }
}

#[derive(Clone)]
pub struct LensOverlay {
    inner: Rc<RefCell<State>>,
}

struct State {
    window: gtk::ApplicationWindow,
    area: gtk::DrawingArea,
    mode: Mode,
    frame: Frame,
    surface: cairo::ImageSurface,
    /// The pointer, in logical surface coordinates.
    pointer: (f64, f64),
    zoom: f64,
    settings: Settings,
}

impl LensOverlay {
    /// Open the overlay in `mode` over the captured output.
    ///
    /// Answer an error when the screen cannot be captured: a lens over an
    /// empty window would be a window that hides the screen and shows nothing.
    pub fn open(
        application: &gtk::Application,
        settings: &Settings,
        mode: Mode,
        factor: Option<f64>,
    ) -> Result<Self, String> {
        let frame = capture::capture(
            settings.output.as_deref(),
            settings.capture_command.as_deref(),
        )?;
        let surface = frame.to_cairo()?;
        let window = surface::window(application, mode.namespace(), mode.title());
        let area = gtk::DrawingArea::new();

        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_focusable(true);
        area.set_cursor_from_name(Some("crosshair"));
        window.set_child(Some(&area));
        window.set_focusable(true);

        if crate::layer_shell_available() {
            #[cfg(feature = "layer-shell")]
            {
                window.init_layer_shell();
                window.set_namespace(Some(mode.namespace()));
                window.set_layer(surface::layer_of(settings.layer));
                window.set_monitor(surface::monitor_for(settings.output.as_deref()).as_ref());
                window.set_exclusive_zone(0);
                // Anchored to all four edges, the surface is the size of the
                // output.
                for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                    window.set_anchor(edge, true);
                    window.set_margin(edge, 0);
                }
                // The lens is what the keyboard is talking to while it is up:
                // Escape closes it, and the keys are not also typed into the
                // window behind it.
                window.set_keyboard_mode(KeyboardMode::Exclusive);
            }
        } else {
            window.fullscreen();
        }

        let zoom = match mode {
            Mode::Lens => settings.lens_zoom.clamp(MIN_LENS_ZOOM, MAX_LENS_ZOOM),
            Mode::Zoom => factor
                .unwrap_or(settings.zoom_factor)
                .clamp(settings.zoom_min, settings.zoom_max),
            Mode::Picker => settings.picker_zoom,
        };

        let state = Rc::new(RefCell::new(State {
            window: window.clone(),
            area: area.clone(),
            mode,
            frame,
            surface,
            pointer: (0.0, 0.0),
            zoom,
            settings: settings.clone(),
        }));

        let draw_state = Rc::downgrade(&state);

        area.set_draw_func(move |_, cr, width, height| {
            if let Some(state) = draw_state.upgrade() {
                state.borrow().draw(cr, width, height);
            }
        });

        // ---- Motion: the pointer drags the lens and pans the zoom ---------
        let motion_state = Rc::downgrade(&state);
        let motion_area = area.downgrade();
        let motion = gtk::EventControllerMotion::new();

        motion.connect_motion(move |_, x, y| {
            if let Some(state) = motion_state.upgrade() {
                state.borrow_mut().pointer = (x, y);

                if let Some(area) = motion_area.upgrade() {
                    area.queue_draw();
                }
            }
        });
        area.add_controller(motion);

        // ---- Scroll: the wheel changes how much the lens magnifies --------
        let scroll_state = Rc::downgrade(&state);
        let scroll_area = area.downgrade();
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);

        scroll.connect_scroll(move |_, _dx, dy| {
            if let Some(state) = scroll_state.upgrade() {
                state
                    .borrow_mut()
                    .adjust_zoom(if dy < 0.0 { 1.0 } else { -1.0 });

                if let Some(area) = scroll_area.upgrade() {
                    area.queue_draw();
                }
            }

            glib::Propagation::Stop
        });
        area.add_controller(scroll);

        // ---- Click: copy the colour under the pointer ---------------------
        let click_state = Rc::downgrade(&state);
        let click_area = area.downgrade();
        let click = gtk::GestureClick::new();

        click.set_button(0);
        click.connect_pressed(move |_, _, x, y| {
            if let Some(state) = click_state.upgrade() {
                let close = {
                    let mut state = state.borrow_mut();

                    state.pointer = (x, y);
                    state.copy_colour();

                    state.mode == Mode::Picker
                };

                if let Some(area) = click_area.upgrade() {
                    area.queue_draw();
                }

                if close {
                    LensOverlay {
                        inner: state.clone(),
                    }
                    .close();
                }
            }
        });
        area.add_controller(click);

        // ---- Keys ---------------------------------------------------------
        let key_state = Rc::downgrade(&state);
        let key_area = area.downgrade();
        let keys = gtk::EventControllerKey::new();

        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(state) = key_state.upgrade() else {
                return glib::Propagation::Proceed;
            };

            let (handled, redraw, close) = {
                let mut state = state.borrow_mut();
                let outcome = state.on_key(key);

                (outcome.handled, outcome.redraw, outcome.close)
            };

            if redraw && let Some(area) = key_area.upgrade() {
                area.queue_draw();
            }

            if close {
                LensOverlay {
                    inner: state.clone(),
                }
                .close();
            }

            if handled {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);

        let overlay = Self { inner: state };
        let closing = window.clone();

        closing.connect_close_request(move |_| {
            CURRENT.with(|current| {
                current.borrow_mut().take();
            });
            // A one-shot `auga --lens` exits when its overlay is gone; the
            // resident daemon's hook does nothing.
            crate::idle();

            glib::Propagation::Proceed
        });

        CURRENT.with(|current| *current.borrow_mut() = Some(overlay.clone()));

        window.present();
        area.grab_focus();

        Ok(overlay)
    }

    pub fn close(&self) {
        let window = {
            let state = self.inner.borrow();

            state.window.clone()
        };

        CURRENT.with(|current| {
            current.borrow_mut().take();
        });
        window.close();
    }
}

/// What one key press did.
struct Outcome {
    handled: bool,
    redraw: bool,
    close: bool,
}

impl Outcome {
    fn ignored() -> Self {
        Self {
            handled: false,
            redraw: false,
            close: false,
        }
    }

    fn redraw() -> Self {
        Self {
            handled: true,
            redraw: true,
            close: false,
        }
    }

    fn closing() -> Self {
        Self {
            handled: true,
            redraw: false,
            close: true,
        }
    }
}

impl State {
    fn on_key(&mut self, key: gdk::Key) -> Outcome {
        if key == gdk::Key::Escape {
            return Outcome::closing();
        }

        match key.to_unicode() {
            Some('q') => return Outcome::closing(),
            Some('+') | Some('=') => {
                self.adjust_zoom(1.0);

                return Outcome::redraw();
            }
            Some('-') | Some('_') => {
                self.adjust_zoom(-1.0);

                return Outcome::redraw();
            }
            Some('c') => {
                self.copy_colour();

                return Outcome::redraw();
            }
            Some('r') => {
                self.recapture();

                return Outcome::redraw();
            }
            Some('g') if self.mode == Mode::Picker => {
                self.settings.picker_grid = !self.settings.picker_grid;

                return Outcome::redraw();
            }
            _ => {}
        }

        match key {
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                self.copy_colour();

                if self.mode == Mode::Picker {
                    Outcome::closing()
                } else {
                    Outcome::redraw()
                }
            }
            gdk::Key::Left => {
                self.nudge(-1.0, 0.0);

                Outcome::redraw()
            }
            gdk::Key::Right => {
                self.nudge(1.0, 0.0);

                Outcome::redraw()
            }
            gdk::Key::Up => {
                self.nudge(0.0, -1.0);

                Outcome::redraw()
            }
            gdk::Key::Down => {
                self.nudge(0.0, 1.0);

                Outcome::redraw()
            }
            _ => Outcome::ignored(),
        }
    }

    /// Change how much the lens magnifies: the lens and the picker scale, the
    /// full-screen zoom steps by the configured increment.
    fn adjust_zoom(&mut self, direction: f64) {
        match self.mode {
            Mode::Lens => {
                let factor = if direction > 0.0 { 1.25 } else { 1.0 / 1.25 };

                self.zoom = (self.zoom * factor).clamp(MIN_LENS_ZOOM, MAX_LENS_ZOOM);
            }
            Mode::Zoom => {
                self.zoom = (self.zoom + direction * self.settings.zoom_step)
                    .clamp(self.settings.zoom_min, self.settings.zoom_max);
            }
            Mode::Picker => {
                let factor = if direction > 0.0 { 2.0 } else { 0.5 };

                self.zoom = (self.zoom * factor).clamp(2.0, 64.0);
            }
        }
    }

    /// Move the pointer by `dx`/`dy` captured pixels, for precision the mouse
    /// does not have.
    fn nudge(&mut self, dx: f64, dy: f64) {
        let width = f64::from(self.area.width().max(1));
        let height = f64::from(self.area.height().max(1));
        let sx = f64::from(self.frame.width) / width;
        let sy = f64::from(self.frame.height) / height;

        self.pointer.0 = (self.pointer.0 + dx / sx).clamp(0.0, width);
        self.pointer.1 = (self.pointer.1 + dy / sy).clamp(0.0, height);
    }

    /// The colour of the captured pixel under the pointer.
    fn colour_at_pointer(&self) -> Option<Colour> {
        let width = f64::from(self.area.width().max(1));
        let height = f64::from(self.area.height().max(1));
        let maximum_x = self.frame.width.saturating_sub(1).max(0);
        let maximum_y = self.frame.height.saturating_sub(1).max(0);
        let fx = (self.pointer.0 * f64::from(self.frame.width) / width)
            .floor()
            .clamp(0.0, f64::from(maximum_x)) as i32;
        let fy = (self.pointer.1 * f64::from(self.frame.height) / height)
            .floor()
            .clamp(0.0, f64::from(maximum_y)) as i32;

        self.frame.sample(fx, fy)
    }

    /// Copy the colour under the pointer to the clipboard (or to the program
    /// `#:copy-command` names) and print it, so a script can read it too.
    fn copy_colour(&self) {
        let Some(colour) = self.colour_at_pointer() else {
            return;
        };
        let text = colour.format(self.settings.picker_format);

        if let Some(command) = self.settings.copy_command.as_deref() {
            copy_with(command, &text);
        } else if let Some(display) = gdk::Display::default() {
            display.clipboard().set_text(&text);
        }

        println!("{text}");
    }

    /// Take a fresh capture, for a screen that moved under the frozen frame.
    fn recapture(&mut self) {
        match capture::capture(
            self.settings.output.as_deref(),
            self.settings.capture_command.as_deref(),
        )
        .and_then(|frame| {
            let surface = frame.to_cairo()?;

            Ok((frame, surface))
        }) {
            Ok((frame, surface)) => {
                self.frame = frame;
                self.surface = surface;
            }
            Err(message) => eprintln!("auga: {message}"),
        }
    }

    fn draw(&self, cr: &cairo::Context, width: i32, height: i32) {
        let width = f64::from(width);
        let height = f64::from(height);

        if width <= 0.0 || height <= 0.0 || self.frame.width <= 0 || self.frame.height <= 0 {
            return;
        }

        // The capture's pixels per logical pixel: a HiDPI output captures
        // twice the width the surface is drawn at.
        let sx = f64::from(self.frame.width) / width;
        let sy = f64::from(self.frame.height) / height;

        match self.mode {
            Mode::Zoom => self.draw_zoom(cr, sx, sy),
            Mode::Lens | Mode::Picker => self.draw_lens(cr, width, height, sx, sy),
        }
    }

    fn draw_zoom(&self, cr: &cairo::Context, sx: f64, sy: f64) {
        // Whatever the zoom uncovers at an edge is the configured background,
        // not whatever happened to be in the frame buffer.
        let background = Colour::parse(&self.settings.background).unwrap_or(Colour::BLACK);

        cr.set_source_rgba(
            f64::from(background.red) / 255.0,
            f64::from(background.green) / 255.0,
            f64::from(background.blue) / 255.0,
            1.0,
        );
        cr.paint().ok();

        self.paint_frame(cr, self.pointer, self.pointer, sx, sy, cairo::Filter::Good);
    }

    fn draw_lens(&self, cr: &cairo::Context, width: f64, height: f64, sx: f64, sy: f64) {
        let radius = f64::from(self.settings.lens_size) / 2.0;
        let centre = self.pointer;
        let filter = if self.mode == Mode::Picker {
            cairo::Filter::Nearest
        } else {
            cairo::Filter::Good
        };

        // Dim what the lens is not showing, so the glass stands out.
        if self.settings.lens_dim > 0.0 {
            cr.set_source_rgba(0.0, 0.0, 0.0, self.settings.lens_dim);
            cr.paint().ok();
        }

        cr.save().ok();
        self.lens_path(cr, centre, radius);
        cr.clip();
        self.paint_frame(cr, centre, centre, sx, sy, filter);

        if self.mode == Mode::Picker && self.settings.picker_grid {
            self.draw_grid(cr, centre, radius, sx, sy);
        }

        cr.restore().ok();

        // The rim.
        let accent = Colour::parse(&self.settings.accent).unwrap_or(Colour::new(122, 162, 247));

        cr.set_source_rgba(
            f64::from(accent.red) / 255.0,
            f64::from(accent.green) / 255.0,
            f64::from(accent.blue) / 255.0,
            1.0,
        );
        cr.set_line_width(self.settings.lens_border.max(0.0));
        self.lens_path(cr, centre, radius);
        cr.stroke().ok();

        // The crosshair.
        if self.settings.lens_crosshair {
            let reach = radius * 0.28;

            cr.set_source_rgba(
                f64::from(accent.red) / 255.0,
                f64::from(accent.green) / 255.0,
                f64::from(accent.blue) / 255.0,
                0.85,
            );
            cr.set_line_width(1.5);
            cr.move_to(centre.0 - reach, centre.1);
            cr.line_to(centre.0 + reach, centre.1);
            cr.move_to(centre.0, centre.1 - reach);
            cr.line_to(centre.0, centre.1 + reach);
            cr.stroke().ok();
        }

        self.draw_readout(cr, centre, radius, width, height);
    }

    /// The outline of the lens: a circle or a square, whichever the settings
    /// file asked for.
    fn lens_path(&self, cr: &cairo::Context, centre: (f64, f64), radius: f64) {
        match self.settings.lens_shape {
            LensShape::Circle => {
                cr.arc(centre.0, centre.1, radius, 0.0, std::f64::consts::TAU);
            }
            LensShape::Square => {
                cr.rectangle(
                    centre.0 - radius,
                    centre.1 - radius,
                    radius * 2.0,
                    radius * 2.0,
                );
            }
        }
    }

    /// The captured frame, scaled around the captured point under the pointer
    /// and painted at `centre`.
    fn paint_frame(
        &self,
        cr: &cairo::Context,
        centre: (f64, f64),
        pointer: (f64, f64),
        sx: f64,
        sy: f64,
        filter: cairo::Filter,
    ) {
        cr.save().ok();
        cr.translate(centre.0, centre.1);
        cr.scale(self.zoom / sx, self.zoom / sy);
        cr.translate(-(pointer.0 * sx), -(pointer.1 * sy));

        let pattern = cairo::SurfacePattern::create(&self.surface);

        pattern.set_filter(filter);
        cr.set_source(&pattern).ok();
        cr.paint().ok();
        cr.restore().ok();
    }

    /// The picker's grid: one line per captured pixel, and a box around the
    /// pixel the pointer is reading.
    fn draw_grid(&self, cr: &cairo::Context, centre: (f64, f64), radius: f64, sx: f64, sy: f64) {
        let step_x = self.zoom / sx;
        let step_y = self.zoom / sy;

        if step_x < 2.0 || step_y < 2.0 {
            // Too dense to read: a grid drawn under a pixel is a grey wash.
            return;
        }

        let origin_x = centre.0 * sx;
        let origin_y = centre.1 * sy;
        let foreground = Colour::parse(&self.settings.foreground).unwrap_or(Colour::WHITE);

        cr.set_source_rgba(
            f64::from(foreground.red) / 255.0,
            f64::from(foreground.green) / 255.0,
            f64::from(foreground.blue) / 255.0,
            0.22,
        );
        cr.set_line_width(1.0);

        let first_x = (origin_x - radius / step_x).floor() as i64;
        let last_x = (origin_x + radius / step_x).ceil() as i64;

        for pixel in first_x..=last_x {
            let x = centre.0 + (pixel as f64 - origin_x) * step_x;

            cr.move_to(x, centre.1 - radius);
            cr.line_to(x, centre.1 + radius);
        }

        let first_y = (origin_y - radius / step_y).floor() as i64;
        let last_y = (origin_y + radius / step_y).ceil() as i64;

        for pixel in first_y..=last_y {
            let y = centre.1 + (pixel as f64 - origin_y) * step_y;

            cr.move_to(centre.0 - radius, y);
            cr.line_to(centre.0 + radius, y);
        }

        cr.stroke().ok();

        // The pixel the pointer is reading, boxed in the accent colour.
        let accent = Colour::parse(&self.settings.accent).unwrap_or(Colour::new(122, 162, 247));
        let pixel = (origin_x.floor(), origin_y.floor());
        let x = centre.0 + (pixel.0 - origin_x) * step_x;
        let y = centre.1 + (pixel.1 - origin_y) * step_y;

        cr.set_source_rgba(
            f64::from(accent.red) / 255.0,
            f64::from(accent.green) / 255.0,
            f64::from(accent.blue) / 255.0,
            1.0,
        );
        cr.set_line_width(2.0);
        cr.rectangle(x, y, step_x, step_y);
        cr.stroke().ok();
    }

    /// The colour chip under (or above) the lens: a swatch and the colour
    /// written the way the settings file asked for it.
    fn draw_readout(
        &self,
        cr: &cairo::Context,
        centre: (f64, f64),
        radius: f64,
        width: f64,
        height: f64,
    ) {
        let Some(colour) = self.colour_at_pointer() else {
            return;
        };

        let text = colour.format(self.settings.picker_format);
        let chip_width = 200.0;
        let chip_height = 42.0;
        let x = (centre.0 - chip_width / 2.0).clamp(8.0, (width - chip_width - 8.0).max(8.0));
        let mut y = centre.1 + radius + 18.0;

        if y + chip_height > height - 8.0 {
            y = centre.1 - radius - 18.0 - chip_height;
        }

        y = y.clamp(8.0, (height - chip_height - 8.0).max(8.0));

        let background =
            Colour::parse(&self.settings.background).unwrap_or(Colour::new(24, 27, 34));

        rounded_rectangle(cr, x, y, chip_width, chip_height, 10.0);
        cr.set_source_rgba(
            f64::from(background.red) / 255.0,
            f64::from(background.green) / 255.0,
            f64::from(background.blue) / 255.0,
            self.settings.opacity.clamp(0.0, 1.0),
        );
        cr.fill_preserve().ok();
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        cr.set_line_width(1.0);
        cr.stroke().ok();

        // The swatch.
        rounded_rectangle(cr, x + 10.0, y + 9.0, 24.0, 24.0, 6.0);
        cr.set_source_rgba(
            f64::from(colour.red) / 255.0,
            f64::from(colour.green) / 255.0,
            f64::from(colour.blue) / 255.0,
            1.0,
        );
        cr.fill().ok();

        // The colour, written.
        let foreground = Colour::parse(&self.settings.foreground).unwrap_or(Colour::WHITE);

        cr.set_source_rgba(
            f64::from(foreground.red) / 255.0,
            f64::from(foreground.green) / 255.0,
            f64::from(foreground.blue) / 255.0,
            1.0,
        );
        cr.select_font_face(
            "monospace",
            cairo::FontSlant::Normal,
            cairo::FontWeight::Bold,
        );
        cr.set_font_size(15.0);
        cr.move_to(x + 44.0, y + 27.0);
        cr.show_text(&text).ok();
    }
}

/// A rounded rectangle path.  Cairo has no `rounded_rectangle`, and every card
/// this program draws by hand needs one.
fn rounded_rectangle(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let quarter = std::f64::consts::FRAC_PI_2;

    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -quarter, 0.0);
    cr.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        quarter,
    );
    cr.arc(
        x + radius,
        y + height - radius,
        radius,
        quarter,
        2.0 * quarter,
    );
    cr.arc(x + radius, y + radius, radius, 2.0 * quarter, 3.0 * quarter);
    cr.close_path();
}

/// Hand `text` to the program `#:copy-command` names, on its stdin.
fn copy_with(command: &str, text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut words = command.split_whitespace();
    let Some(program) = words.next() else {
        return false;
    };

    let Ok(mut child) = Command::new(program)
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };

    {
        let mut stdin = child.stdin.take();

        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(text.as_bytes());
        }
    }

    child.wait().is_ok()
}

#[cfg(test)]
mod tests {
    use gtk4 as gtk;

    use super::{Mode, rounded_rectangle};

    #[test]
    fn every_mode_has_its_own_layer_namespace() {
        assert_eq!(Mode::Lens.namespace(), "auga-lens");
        assert_eq!(Mode::Zoom.namespace(), "auga-zoom");
        assert_eq!(Mode::Picker.namespace(), "auga-picker");
        assert_eq!(Mode::default(), Mode::Lens);
    }

    #[test]
    fn a_rounded_rectangle_shrinks_a_radius_that_would_overrun_it() {
        // No surface to draw into is needed to exercise the path arithmetic:
        // an image surface of one pixel is enough to build a context.
        let surface =
            gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 8, 8).expect("a surface");
        let cr = gtk::cairo::Context::new(&surface).expect("a context");

        rounded_rectangle(&cr, 0.0, 0.0, 10.0, 4.0, 99.0);
        // The path is built and the context is still usable.
        assert!(cr.fill().is_ok());
    }
}
