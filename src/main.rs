// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! AugaLens's command line and GTK application.
//!
//! The process is a single-instance GApplication.  A bare `auga-lens` is the
//! resident daemon: it listens to the keyboard for the key HUD, watches the
//! backlight, the default sink and the session's MPRIS player for the OSD, and
//! stays out of the way otherwise.  Every other verb — `--lens`, `--zoom`,
//! `--pick`, `--osd`, `--reload` — is forwarded to the daemon that is already
//! running, or starts a one-shot process that exits when its surface is gone.
//!
//! The program configures itself: libguile evaluates
//! `$XDG_CONFIG_HOME/auga-lens/settings.scm` (or `--config PATH`), a save is picked
//! up by a watch while the daemon keeps running, and `--print-config` prints
//! what the program resolved without needing a display.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gtk::gio;
use gtk::glib::prelude::*;
use gtk::prelude::*;
use gtk4 as gtk;

use auga_lens::control::{self, CallError};
use auga_lens::keyhud::{self, KeyHudSurface};
use auga_lens::keys;
use auga_lens::lens::{self, LensOverlay, Mode};
use auga_lens::levels;
use auga_lens::media;
use auga_lens::osd::{self, Osd, OsdSurface};
use auga_lens::settings::{self, Settings};
use auga_lens::{VERSION, stylesheet};

const HELP: &str = "\
auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops

Usage: auga-lens [OPTIONS]

  --lens               Open the magnifying lens; it follows the pointer
  --zoom [FACTOR]      Open the full-screen zoom around the pointer
                       (FACTOR is 1 to 32; the settings decide when omitted)
  --pick               Open the colour picker: a magnified pixel grid, copied
                       on click or Enter
  --key-hud            Start the key HUD, which shows the keys you press
  --osd KIND [LEVEL] [DETAIL]
                       Show a volume/brightness card now.  KIND is volume,
                       brightness, microphone, backlight, media (the track
                       that is playing) or any word; LEVEL is 0-100, mute or
                       unmute; DETAIL is a line under the name
  --reload             Re-read the settings file in the running daemon
  --quit               Stop the daemon that is already running

  --config PATH        Read this Scheme settings file
                       (default: $XDG_CONFIG_HOME/auga-lens/settings.scm)
  --print-config       Print the resolved settings and exit; no display needed
  --style-css FILE     Read extra stylesheet from FILE; beats the configured one
  -h, --help           Show this help
  -V, --version        Show the version

A bare `auga-lens` is the resident daemon: it draws the key HUD, the volume and
brightness card from the backlight and the default sink, and the now-playing
card from the session's MPRIS player.  The interactive overlay takes one
capture with `grim` when it opens; a session without grim names its own capture
program with #:capture-command.

While the lens, the zoom or the picker is open:
  Escape, q            close it
  +, -, wheel          change the magnification
  c, Enter, click      copy the colour under the pointer (and print it)
  r                    take a fresh capture
  g                    turn the picker's pixel grid on or off (picker only)
  arrows               nudge the pointer one captured pixel at a time
";

/// One command an invocation asks for, after the flags have been read.
#[derive(Debug, Clone, PartialEq)]
enum Command {
    Lens,
    Zoom(Option<f64>),
    Pick,
    KeyHud,
    Osd(Osd),
    Reload,
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Options {
    config: Option<PathBuf>,
    print_config: bool,
    style_css: Option<PathBuf>,
    command: Option<Command>,
}

thread_local! {
    static APPLICATION: RefCell<Option<gtk::Application>> = const { RefCell::new(None) };
    /// Whether this process is the resident daemon: a bare `auga-lens` or
    /// `--key-hud`.  A one-shot invocation is not, and exits when its card or
    /// overlay is gone.
    static RESIDENT: Cell<bool> = const { Cell::new(false) };
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static CONFIG: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The file watches, kept alive for as long as the daemon runs: dropping a
    /// monitor is what stops it.
    static CONFIG_WATCH: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
    /// The paths those watches cover, so a reload does not rebuild them.
    static WATCHED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// A `--style-css` from any command line, re-applied on every load so it
    /// keeps beating the configured stylesheet.
    static CLI_CSS: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The last read failure reported, so one save is not reported per event.
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<Command>> = const { RefCell::new(None) };
    /// The hold that keeps the resident daemon running with no window up.
    static HOLD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    static WATCHER: RefCell<Option<levels::Watcher>> = const { RefCell::new(None) };
    /// The session's media player, watched over MPRIS.  The resident daemon
    /// owns it; a one-shot `--osd media` asks the bus itself and exits.
    static MEDIA_WATCHER: RefCell<Option<media::Watcher>> = const { RefCell::new(None) };
    /// Whether this process is the resident daemon: a save only starts or
    /// retires the key reader while one is running.
    static DAEMON: Cell<bool> = const { Cell::new(false) };
    /// Whether the display's monitors are being watched.
    static MONITORS_WATCHED: Cell<bool> = const { Cell::new(false) };
    /// The control object the resident daemon exports, kept alive for as long
    /// as the daemon runs: dropping it unregisters the interface.
    static CONTROL: RefCell<Option<gio::RegistrationId>> = const { RefCell::new(None) };
    static KEY_LISTENER: Cell<bool> = const { Cell::new(false) };
    /// The input devices the listener is reading, and a generation that
    /// retires a listener whose devices a reload replaced.
    /// The devices the key HUD wants to read, or `None` when the HUD is off
    /// and no reader should be running.
    static INPUT_DEVICES: RefCell<Option<Vec<PathBuf>>> = const { RefCell::new(None) };
    static INPUT_GENERATION: Cell<u64> = const { Cell::new(0) };
    /// The code a one-shot invocation exits with when something it asked for
    /// could not be done.
    static EXIT: Cell<u8> = const { Cell::new(0) };
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    if arguments
        .iter()
        .any(|argument| argument == "-h" || argument == "--help")
    {
        print!("{HELP}");

        return ExitCode::SUCCESS;
    }

    if arguments
        .iter()
        .any(|argument| argument == "-V" || argument == "--version")
    {
        println!("auga-lens {VERSION}");

        return ExitCode::SUCCESS;
    }

    let options = match parse_options(&arguments) {
        Ok(options) => options,
        Err(message) => return usage_error(&message),
    };

    // `--print-config` answers from the same reader the daemon uses, and
    // returns before GTK is started: it needs no display.
    if options.print_config {
        return print_config(&options);
    }

    // The verbs that have an answer ask the daemon that is already running
    // over its control interface.  A `--osd` with no daemon to answer is a
    // one-shot card, and falls through to the application below.
    if let Some(command) = &options.command {
        let answered = match command {
            Command::Reload => Some(reload_command(&options)),
            Command::Quit => Some(quit_command()),
            Command::Osd(osd) => osd_command(osd),
            _ => None,
        };

        if let Some(exit) = answered {
            return exit;
        }
    }

    // A surface that finishes lets a one-shot invocation exit, while the
    // resident daemon's hook does nothing.
    auga_lens::set_idle_hook(|| {
        let application = APPLICATION.with(|slot| slot.borrow().clone());

        if let Some(application) = application {
            maybe_quit(&application);
        }
    });

    let application = gtk::Application::builder()
        .application_id("org.jointhefreeworld.augalens")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    application.connect_command_line(|application, command_line| {
        let arguments: Vec<String> = command_line
            .arguments()
            .into_iter()
            .skip(1)
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();

        let options = match parse_options(&arguments) {
            Ok(options) => options,
            Err(message) => {
                eprintln!("auga-lens: {message}; try --help");

                return 2.into();
            }
        };

        // The stylesheet override goes in first so that the read below already
        // applies it.
        if let Some(stylesheet) = options.style_css.clone() {
            CLI_CSS.with(|slot| *slot.borrow_mut() = Some(stylesheet));
        }

        PENDING.with(|pending| *pending.borrow_mut() = options.command.clone());

        // A later invocation may name another settings file; the daemon then
        // reads and watches that one instead.  An invocation that names none
        // keeps the file the daemon was started with.
        let switched = use_config(&named_config(&options));

        if options.style_css.is_some() && !switched {
            reload_settings();
        }

        application.activate();

        0.into()
    });

    application.connect_activate(activate);

    let _ = application.run();

    ExitCode::from(EXIT.with(|code| code.get()))
}

fn parse_options(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = arguments.iter().peekable();

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--print-config" => options.print_config = true,
            "--config" => {
                let path = args
                    .next()
                    .ok_or_else(|| "--config needs a path".to_owned())?;

                options.config = Some(PathBuf::from(path));
            }
            "--style-css" => {
                let path = args
                    .next()
                    .ok_or_else(|| "--style-css needs a file".to_owned())?;

                // Read once so a bad path is still the usage error it has
                // always been, and the running stylesheet can be re-applied.
                std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;

                options.style_css = Some(PathBuf::from(path));
            }
            "--lens" => options.command = Some(Command::Lens),
            "--zoom" => {
                let factor = match args.peek().map(|token| token.as_str()) {
                    Some(token) if !token.starts_with("--") => {
                        let value = token.parse::<f64>().map_err(|_| {
                            format!("--zoom wants a factor such as 2.5 (got '{token}')")
                        })?;

                        if !(settings::MIN_ZOOM_FACTOR..=settings::MAX_ZOOM_FACTOR).contains(&value)
                        {
                            return Err(format!(
                                "--zoom wants a factor from {} to {} (got '{token}')",
                                settings::MIN_ZOOM_FACTOR,
                                settings::MAX_ZOOM_FACTOR
                            ));
                        }

                        args.next();

                        Some(value)
                    }
                    _ => None,
                };

                options.command = Some(Command::Zoom(factor));
            }
            "--pick" => options.command = Some(Command::Pick),
            "--key-hud" => options.command = Some(Command::KeyHud),
            "--osd" => options.command = Some(Command::Osd(parse_osd(&mut args)?)),
            "--reload" => options.command = Some(Command::Reload),
            "--quit" => options.command = Some(Command::Quit),
            "-h" | "--help" | "-V" | "--version" => {}
            other => return Err(format!("unknown option '{other}'")),
        }
    }

    Ok(options)
}

/// Read one `--osd KIND [LEVEL] [DETAIL]` request.
///
/// The kind is any word AugaLens knows (`volume`, `brightness`, `microphone`,
/// `backlight`) or any word at all, which becomes a card of its own.  The
/// level is a percentage, `mute` or `unmute`; the detail is a free line under
/// the name.  A token that starts with `--` is the next flag, not a value, so
/// `auga-lens --osd volume 40 --reload` asks for a card and a reload.
fn parse_osd<'a, I>(args: &mut std::iter::Peekable<I>) -> Result<Osd, String>
where
    I: Iterator<Item = &'a String>,
{
    let kind = args
        .next()
        .ok_or_else(|| {
            "--osd needs a kind (volume, brightness, microphone, backlight or any word)".to_owned()
        })?
        .clone();
    let mut value = -1i32;
    let mut muted = false;

    if let Some(level) = args
        .peek()
        .map(|token| token.as_str())
        .filter(|token| !token.starts_with("--"))
    {
        match level {
            "mute" | "muted" => {
                muted = true;
                value = 0;
            }
            "unmute" | "unmuted" => {
                muted = false;
            }
            other => {
                value = other.parse::<i32>().map_err(|_| {
                    format!("--osd wants a level from 0 to 100, mute or unmute (got '{other}')")
                })?;

                if !(0..=100).contains(&value) {
                    return Err(format!("--osd wants a level from 0 to 100 (got '{other}')"));
                }
            }
        }

        args.next();
    }

    let detail = args
        .peek()
        .map(|token| token.as_str())
        .filter(|token| !token.starts_with("--"))
        .map(|token| token.to_owned());

    if detail.is_some() {
        args.next();
    }

    Ok(osd::from_parts(
        &kind,
        value,
        detail.as_deref().unwrap_or_default(),
        muted,
    ))
}

// ---------------------------------------------------------------------------
// Control
// ---------------------------------------------------------------------------

/// `auga-lens --osd`: ask the daemon to draw the card, or answer `None` when no
/// daemon is running so the one-shot application below draws its own.
fn osd_command(osd: &Osd) -> Option<ExitCode> {
    let parameters = (
        osd.kind.name(),
        osd.value.map_or(-1, i32::from),
        osd.detail.clone().unwrap_or_default(),
        osd.muted,
    )
        .to_variant();

    match control::call("ShowOsd", Some(&parameters)) {
        Ok(value) if control::one::<bool>(&value).unwrap_or(false) => Some(ExitCode::SUCCESS),
        Ok(_) => {
            eprintln!("auga-lens: the OSD is off in this session (#:osd? #f)");

            Some(ExitCode::from(1))
        }
        Err(CallError::NotRunning) => None,
        Err(CallError::Other(message)) => {
            eprintln!("auga-lens: {message}");

            Some(ExitCode::from(1))
        }
    }
}

/// `auga-lens --reload`: ask the daemon to re-read its settings file and exit with
/// the answer.  With no daemon running the named file is read here instead, so
/// a keybinding or a script gets the same answer either way.
fn reload_command(options: &Options) -> ExitCode {
    match control::call("Reload", None) {
        Ok(value) => {
            if control::one::<bool>(&value).unwrap_or(false) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(CallError::NotRunning) => {
            let config = named_config(options);

            match settings::load(&config) {
                Ok(_) => {
                    eprintln!(
                        "auga-lens: settings from {} (no daemon is running)",
                        config.display()
                    );

                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("auga-lens: {message}");

                    ExitCode::from(1)
                }
            }
        }
        Err(CallError::Other(message)) => {
            eprintln!("auga-lens: {message}");

            ExitCode::from(1)
        }
    }
}

/// `auga-lens --quit`: stop the daemon that is running.  Nothing to stop is not an
/// error: a script that stops a daemon it may already have stopped exits 0.
fn quit_command() -> ExitCode {
    match control::call("Quit", None) {
        Ok(_) | Err(CallError::NotRunning) => ExitCode::SUCCESS,
        Err(CallError::Other(message)) => {
            eprintln!("auga-lens: {message}");

            ExitCode::from(1)
        }
    }
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// The settings file a command line asks for: the one it names, or the one the
/// daemon is already reading, or the default.
fn named_config(options: &Options) -> PathBuf {
    if let Some(path) = options.config.clone() {
        return path;
    }

    CONFIG
        .with(|current| current.borrow().clone())
        .unwrap_or_else(settings::default_config_path)
}

/// The settings in force, or the defaults before the first read.
fn current_settings() -> Settings {
    SETTINGS
        .with(|slot| slot.borrow().clone())
        .unwrap_or_default()
}

/// Point the daemon at `path` and watch it.  Answer whether this switched the
/// file, because a caller with a new stylesheet has to reload the old one.
fn use_config(path: &Path) -> bool {
    let switched = CONFIG.with(|current| {
        let mut current = current.borrow_mut();

        if current.as_deref() == Some(path) {
            return false;
        }

        *current = Some(path.to_owned());

        true
    });

    if switched {
        reload_settings();
        watch_config();
    }

    switched
}

/// Read the settings file and apply it.  A file that cannot be read is
/// reported and what the daemon already had stays in force, so a half-written
/// save never takes the look away.  Answer whether the file was read.
fn reload_settings() -> bool {
    let Some(path) = CONFIG.with(|current| current.borrow().clone()) else {
        apply_settings(current_settings());

        return false;
    };

    match settings::load(&path) {
        Ok(settings) => {
            LAST_ERROR.with(|last| *last.borrow_mut() = None);

            if apply_settings(settings) {
                eprintln!("auga-lens: settings from {}", path.display());
                // The stylesheet the settings name may be a different file
                // than the one being watched, so the watches follow it.
                watch_config();
            }

            true
        }
        Err(message) => {
            // A save of a file that was already read keeps the settings it
            // produced; a first read that fails has nothing to keep.
            let had_previous = SETTINGS.with(|slot| slot.borrow().is_some());

            if had_previous {
                report_once(&format!("{message}; keeping the previous settings"));
            } else {
                report_once(&message);
            }

            apply_settings(current_settings());

            false
        }
    }
}

/// Put `settings` in force and hand the parts to the surfaces that own them.
/// Answer whether anything actually changed: a file watch reports one save as
/// several events, and only the first of them is worth a repaint or a line.
fn apply_settings(mut settings: Settings) -> bool {
    if let Some(stylesheet) = CLI_CSS.with(|slot| slot.borrow().clone()) {
        settings.set_style_css(stylesheet);
    }

    let warnings = std::mem::take(&mut settings.warnings);
    let changed = SETTINGS.with(|slot| {
        let mut slot = slot.borrow_mut();

        if slot.as_ref() == Some(&settings) {
            return false;
        }

        *slot = Some(settings.clone());

        true
    });

    // The stylesheet file can have changed while not one setting did, and the
    // watch that caught the save calls this with the same settings: the CSS is
    // applied on every read, before the "did anything change?" return.
    stylesheet::apply(&settings);

    if !changed {
        return false;
    }

    for warning in warnings {
        eprintln!("auga-lens: {warning}");
    }

    if let Some(surface) = OsdSurface::current() {
        surface.apply_settings(&settings);
    }

    if let Some(surface) = KeyHudSurface::current() {
        surface.apply_settings(&settings);
    }

    update_watchers(&settings);

    // A reload may turn the key HUD on or off, or name other input devices.
    if DAEMON.get() {
        start_key_listener(&settings);
    }

    true
}

/// Report a message that arrives once per file event once.  A save reaches the
/// watch as several notifications, and the same error three times is noise.
fn report_once(message: &str) {
    let repeated = LAST_ERROR.with(|last| {
        let mut last = last.borrow_mut();

        if last.as_deref() == Some(message) {
            return true;
        }

        *last = Some(message.to_owned());

        false
    });

    if !repeated {
        eprintln!("auga-lens: {message}");
    }
}

/// Watch the settings file and the stylesheet it names.  A save that lands as
/// a rename still arrives as a change to the file, and a broken save is
/// reported by the read that follows it.
fn watch_config() {
    let mut paths: Vec<PathBuf> = Vec::new();

    if let Some(path) = CONFIG.with(|current| current.borrow().clone()) {
        paths.push(path);
    }

    if let Some(stylesheet) = current_settings().style_css
        && !paths.contains(&stylesheet)
    {
        paths.push(stylesheet);
    }

    // A file that does not exist yet is watched all the same: creating the
    // settings file (or the stylesheet it names) for the first time is a save
    // like any other, and ought not to need a restart.

    if WATCHED.with(|watched| *watched.borrow() == paths) {
        return;
    }

    let mut monitors = Vec::new();

    for path in &paths {
        let file = gio::File::for_path(path);
        let monitor =
            match file.monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>) {
                Ok(monitor) => monitor,
                Err(error) => {
                    eprintln!(
                        "auga-lens: cannot watch {}: {error}; a save needs a restart",
                        path.display()
                    );

                    continue;
                }
            };

        monitor.connect_changed(|_, _, _, _| {
            reload_settings();
        });
        monitors.push(monitor);
    }

    CONFIG_WATCH.with(|slot| *slot.borrow_mut() = monitors);
    WATCHED.with(|watched| *watched.borrow_mut() = paths);
}

/// The `--print-config` half: the settings the program would run with, one key
/// per line, from the file, a style file and the defaults in that order.  A
/// file that raises prints the reason and exits 2 rather than printing defaults
/// the program would not run with.
fn print_config(options: &Options) -> ExitCode {
    let config = named_config(options);
    let mut settings = match settings::load(&config) {
        Ok(settings) => settings,
        Err(message) => {
            eprintln!("auga-lens: {message}");

            return ExitCode::from(2);
        }
    };

    if let Some(stylesheet) = options.style_css.clone() {
        settings.set_style_css(stylesheet);
    }

    for warning in &settings.warnings {
        eprintln!("auga-lens: {warning}");
    }

    print!("{}", settings.render(&config));

    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// The daemon and the one-shot verbs
// ---------------------------------------------------------------------------

fn activate(application: &gtk::Application) {
    APPLICATION.with(|slot| *slot.borrow_mut() = Some(application.clone()));

    // A monitor can arrive after the settings file named it, and a resolution
    // or a scale can change under a card that is already on screen: place the
    // cards again when the display's monitors change.  (The interactive
    // overlay asks for a fresh capture on its own.)
    if !MONITORS_WATCHED.replace(true) {
        auga_lens::on_monitors_changed(|| {
            if let Some(surface) = OsdSurface::current() {
                surface.reposition();
            }

            if let Some(surface) = KeyHudSurface::current() {
                surface.reposition();
            }
        });
    }

    let command = PENDING.with(|pending| pending.borrow_mut().take());
    let settings = current_settings();

    match command {
        // A bare `auga-lens` is the resident daemon.
        None | Some(Command::KeyHud) => {
            RESIDENT.set(true);
            ensure_daemon(application, &settings);
            export_control(application);
        }
        Some(Command::Quit) => application.quit(),
        Some(Command::Reload) => {
            if !reload_settings() {
                EXIT.with(|code| code.set(1));
            }
        }
        Some(Command::Osd(osd)) => {
            ensure_osd(application, &settings);

            if !osd::show(osd) {
                eprintln!("auga-lens: the OSD is off in this session (#:osd? #f)");
                EXIT.with(|code| code.set(1));
            }
        }
        Some(Command::Lens) => open_lens(application, &settings, Mode::Lens, None),
        Some(Command::Zoom(factor)) => open_lens(application, &settings, Mode::Zoom, factor),
        Some(Command::Pick) => open_lens(application, &settings, Mode::Picker, None),
    }

    maybe_quit(application);
}

/// Export the control interface a running daemon answers `--reload`, `--osd`
/// and `--quit` on.  Exported once, the first time the daemon is activated.
fn export_control(application: &gtk::Application) {
    if CONTROL.with(|slot| slot.borrow().is_some()) {
        return;
    }

    let quit_application = application.clone();
    let registration = control::export(control::Control {
        reload: Box::new(reload_settings),
        show_osd: Box::new(osd::show),
        quit: Box::new(move || quit_application.quit()),
    });

    CONTROL.with(|slot| *slot.borrow_mut() = registration);
}

/// The resident pieces: the OSD card, the key HUD, the keyboard reader and the
/// two watchers.  Started once; a later activation only updates them.
fn ensure_daemon(application: &gtk::Application, settings: &Settings) {
    DAEMON.set(true);

    let first = OsdSurface::current().is_none() && KeyHudSurface::current().is_none();

    if first {
        stylesheet::apply(settings);
    }

    if OsdSurface::current().is_none() {
        OsdSurface::install(Some(OsdSurface::new(application, settings)));
    }

    if KeyHudSurface::current().is_none() {
        KeyHudSurface::install(Some(KeyHudSurface::new(application, settings)));
    }

    start_key_listener(settings);
    start_watchers(settings);

    // A daemon with no window up would otherwise exit as soon as `activate`
    // returns; the hold is what keeps it resident.
    HOLD.with(|slot| {
        let mut slot = slot.borrow_mut();

        if slot.is_none() {
            *slot = Some(application.hold());
        }
    });
}

/// The OSD card alone, for a one-shot `auga-lens --osd`: the key HUD, the keyboard
/// reader and the watchers are the resident daemon's, and a card a keybinding
/// asked for needs none of them.
fn ensure_osd(application: &gtk::Application, settings: &Settings) {
    if OsdSurface::current().is_none() {
        stylesheet::apply(settings);
        OsdSurface::install(Some(OsdSurface::new(application, settings)));
    }
}

fn open_lens(application: &gtk::Application, settings: &Settings, mode: Mode, factor: Option<f64>) {
    // A second interactive command replaces the overlay the first one left.
    if lens::is_open() {
        lens::close_current();
    }

    if let Err(message) = LensOverlay::open(application, settings, mode, factor) {
        eprintln!("auga-lens: {message}");
        EXIT.with(|code| code.set(1));
    }
}

/// Exit when a one-shot invocation has nothing left on screen.  The resident
/// daemon, and any process with a surface still up, keeps running.
fn maybe_quit(application: &gtk::Application) {
    if RESIDENT.get() {
        return;
    }

    if lens::is_open() || keyhud::is_visible() {
        return;
    }

    if OsdSurface::current().is_some_and(|surface| surface.is_visible()) {
        return;
    }

    application.quit();
}

/// Start the keyboard reader: every key press and release becomes a key HUD
/// event on the thread that owns GTK.
///
/// The reader runs only while `#:key-hud?` is on: a session that turned the
/// HUD off never opens an input device.  A save that names other devices (or
/// turns the HUD on) starts a reader and retires the one before by generation,
/// whose events the handler drops; a save that turns the HUD off retires it
/// and starts nothing.
fn start_key_listener(settings: &Settings) {
    let wanted = if settings.key_hud {
        Some(settings.input_devices.clone())
    } else {
        None
    };

    if INPUT_DEVICES.with(|current| *current.borrow() == wanted) {
        return;
    }

    let generation = INPUT_GENERATION.get() + 1;

    INPUT_GENERATION.set(generation);
    INPUT_DEVICES.with(|current| *current.borrow_mut() = wanted.clone());

    let Some(devices) = wanted else {
        KEY_LISTENER.set(false);

        return;
    };

    KEY_LISTENER.set(true);

    match keys::listen(
        move |event| {
            auga_lens::on_main_thread(move || {
                if INPUT_GENERATION.get() == generation {
                    keyhud::handle(event);
                }
            });
        },
        &devices,
    ) {
        Ok(count) => eprintln!("auga-lens: key HUD listening to {count} input device(s)"),
        Err(message) => {
            KEY_LISTENER.set(false);
            eprintln!("auga-lens: {message}");
            // Let the next activation, or a later save, try again: devices
            // that could not be read are not "already listening".
            INPUT_DEVICES.with(|current| *current.borrow_mut() = None);
        }
    }
}

/// Start the brightness, volume and media watchers once, and turn them on or
/// off as the settings ask on every reload.
fn start_watchers(settings: &Settings) {
    if WATCHER.with(|slot| slot.borrow().is_some()) {
        update_watchers(settings);

        return;
    }

    let watcher = levels::watch(
        |kind, level| {
            // The brightness timer is on the main thread already; the volume
            // reader hops here with each change.
            let _ = osd::show(Osd::from_level(kind, level));
        },
        settings.osd && settings.watch_brightness,
        settings.osd && settings.watch_volume,
    );

    WATCHER.with(|slot| *slot.borrow_mut() = Some(watcher));

    // The media watcher follows the session bus, so a session without one gets
    // a watcher that never fires and the rest of AugaLens none the wiser.
    let media = media::watch(
        |now| {
            let _ = osd::show(Osd::from_now_playing(&now));
        },
        settings.osd && settings.watch_media,
        settings.media_player.clone(),
    );

    MEDIA_WATCHER.with(|slot| *slot.borrow_mut() = Some(media));
}

fn update_watchers(settings: &Settings) {
    WATCHER.with(|slot| {
        if let Some(watcher) = slot.borrow().as_ref() {
            watcher.set_enabled(
                settings.osd && settings.watch_brightness,
                settings.osd && settings.watch_volume,
            );
        }
    });

    MEDIA_WATCHER.with(|slot| {
        if let Some(watcher) = slot.borrow().as_ref() {
            watcher.set_enabled(settings.osd && settings.watch_media);
            watcher.set_player(settings.media_player.clone());
        }
    });
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("auga-lens: {message}; try --help");

    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::{Command, Options, parse_options};
    use auga_lens::osd::{Osd, OsdKind};

    fn arguments(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| (*token).to_owned()).collect()
    }

    #[test]
    fn the_interactive_verbs_parse() {
        assert_eq!(
            parse_options(&arguments(&["--lens"]))
                .expect("parse")
                .command,
            Some(Command::Lens)
        );
        assert_eq!(
            parse_options(&arguments(&["--pick"]))
                .expect("parse")
                .command,
            Some(Command::Pick)
        );
        assert_eq!(
            parse_options(&arguments(&["--key-hud"]))
                .expect("parse")
                .command,
            Some(Command::KeyHud)
        );
        assert_eq!(
            parse_options(&arguments(&["--quit"]))
                .expect("parse")
                .command,
            Some(Command::Quit)
        );
        assert_eq!(
            parse_options(&arguments(&["--reload"]))
                .expect("parse")
                .command,
            Some(Command::Reload)
        );
    }

    #[test]
    fn a_zoom_flag_reads_its_factor_and_a_bare_one_leaves_it_to_the_settings() {
        assert_eq!(
            parse_options(&arguments(&["--zoom"]))
                .expect("parse")
                .command,
            Some(Command::Zoom(None))
        );
        assert_eq!(
            parse_options(&arguments(&["--zoom", "3.5"]))
                .expect("parse")
                .command,
            Some(Command::Zoom(Some(3.5)))
        );
        // A flag after --zoom is the next flag, not a factor.
        assert_eq!(
            parse_options(&arguments(&["--zoom", "--quit"]))
                .expect("parse")
                .command,
            Some(Command::Quit)
        );
        assert!(parse_options(&arguments(&["--zoom", "huge"])).is_err());
        assert!(parse_options(&arguments(&["--zoom", "99"])).is_err());
    }

    #[test]
    fn an_osd_flag_reads_its_kind_level_and_detail() {
        let osd = |tokens: &[&str]| match parse_options(&arguments(tokens))
            .expect("the flags parse")
            .command
        {
            Some(Command::Osd(osd)) => osd,
            other => panic!("expected one OSD, got {other:?}"),
        };

        assert_eq!(
            osd(&["--osd", "volume", "40"]),
            Osd::new(OsdKind::Volume).with_value(40)
        );
        assert_eq!(
            osd(&["--osd", "volume", "mute"]),
            Osd::new(OsdKind::Volume).with_value(0).mute()
        );
        assert_eq!(
            osd(&["--osd", "brightness", "10", "eDP-1"]),
            Osd::new(OsdKind::Brightness)
                .with_value(10)
                .with_detail("eDP-1")
        );
        assert_eq!(
            osd(&["--osd", "recording", "0"]),
            Osd::new(OsdKind::Generic("Recording".to_owned())).with_value(0)
        );
        // A flag after a level is the next flag, not a detail.
        assert_eq!(
            parse_options(&arguments(&["--osd", "volume", "40", "--quit"]))
                .expect("parse")
                .command,
            Some(Command::Quit)
        );
        assert!(parse_options(&arguments(&["--osd"])).is_err());
        assert!(parse_options(&arguments(&["--osd", "volume", "loud"])).is_err());
        assert!(parse_options(&arguments(&["--osd", "volume", "400"])).is_err());
    }

    #[test]
    fn the_configuration_flags_parse_and_an_unknown_one_does_not() {
        let options: Options = parse_options(&arguments(&[
            "--config",
            "/tmp/auga-lens.scm",
            "--print-config",
        ]))
        .expect("parse");

        assert_eq!(
            options.config.as_deref(),
            Some(std::path::Path::new("/tmp/auga-lens.scm"))
        );
        assert!(options.print_config);
        assert_eq!(options.command, None);
        assert!(parse_options(&arguments(&["--magnify"])).is_err());
    }
}
