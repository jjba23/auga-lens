// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The control interface: what a daemon that is already running can be told,
//! and what it answers.
//!
//! A forwarded GApplication invocation can only *ask* the single-instance
//! primary to do something; it cannot bring an answer back, so a forwarded
//! `--reload` could not say "the file raised" and a forwarded `--osd` could
//! not say "the OSD is off in this session".  The three verbs that have an
//! answer ask the daemon over D-Bus instead, the way `dunstctl` and `makoctl`
//! do, and a script can call the same methods with one `gdbus call`.
//!
//! The interface is exported beside the application name
//! (`org.jointhefreeworld.augalens`) at `/org/jointhefreeworld/augalens/Control`, and
//! only by a resident daemon: a one-shot card has nothing to control.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;

use crate::osd::{self, Osd};

/// The name the GApplication holds on the session bus.
pub const BUS_NAME: &str = "org.jointhefreeworld.augalens";
/// Where the control object lives.
pub const PATH: &str = "/org/jointhefreeworld/augalens/Control";
pub const INTERFACE: &str = "org.jointhefreeworld.augalens.Control";

const XML: &str = "<node>
  <interface name='org.jointhefreeworld.augalens.Control'>
    <method name='Reload'>
      <arg type='b' name='read' direction='out'/>
    </method>
    <method name='ShowOsd'>
      <arg type='s' name='kind' direction='in'/>
      <arg type='i' name='value' direction='in'/>
      <arg type='s' name='detail' direction='in'/>
      <arg type='b' name='muted' direction='in'/>
      <arg type='b' name='shown' direction='out'/>
    </method>
    <method name='Quit'/>
  </interface>
</node>";

/// What the daemon does when a control method arrives.  The closures run on
/// the main thread, beside the widgets and the settings they belong to.
pub struct Control {
    /// Re-read the settings file; answer whether it was read.
    pub reload: Box<dyn Fn() -> bool>,
    /// Draw a card; answer whether one was drawn.
    pub show_osd: Box<dyn Fn(Osd) -> bool>,
    /// Stop the daemon.
    pub quit: Box<dyn Fn()>,
}

/// Export the control interface on the session bus.  A bus that is missing or
/// a node that does not parse is reported and the daemon keeps working without
/// it: control is a convenience, not a reason to refuse to run.
pub fn export(control: Control) -> Option<gio::RegistrationId> {
    let connection = match gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("auga-lens: the control interface needs a session bus: {error}");

            return None;
        }
    };
    let info = match gio::DBusNodeInfo::for_xml(XML) {
        Ok(info) => info,
        Err(error) => {
            eprintln!("auga-lens: the control interface did not parse: {error}");

            return None;
        }
    };
    let interface = info.lookup_interface(INTERFACE)?;
    let registration = connection
        .register_object(PATH, &interface)
        .method_call(
            move |_connection,
                  _sender,
                  _object_path,
                  _interface_name,
                  method_name,
                  parameters,
                  invocation| {
                handle(&control, method_name, &parameters, invocation);
            },
        )
        .build();

    match registration {
        Ok(registration) => Some(registration),
        Err(error) => {
            eprintln!("auga-lens: could not export the control interface: {error}");

            None
        }
    }
}

fn handle(
    control: &Control,
    method: &str,
    parameters: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    match method {
        "Reload" => {
            let read = (control.reload)();

            invocation.return_value(Some(&(read,).to_variant()));
        }
        "ShowOsd" => {
            let Some((kind, value, detail, muted)) =
                parameters.get::<(String, i32, String, bool)>()
            else {
                invocation.return_error(gio::DBusError::InvalidArgs, "ShowOsd needs (s i s b)");

                return;
            };
            let osd = osd::from_parts(&kind, value, &detail, muted);
            let shown = (control.show_osd)(osd);

            invocation.return_value(Some(&(shown,).to_variant()));
        }
        "Quit" => {
            // Answer before stopping: the caller has to receive the reply, and
            // the process may be gone by the time it would be written.
            invocation.return_value(None);
            (control.quit)();
        }
        _ => {
            invocation.return_error(
                gio::DBusError::UnknownMethod,
                &format!("AugaLens does not implement {method}"),
            );
        }
    }
}

/// Why a control call did not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Nothing on this bus is a running AugaLens daemon.  A caller with a one-shot
    /// verb of its own (a card a keybinding asked for) can still do it itself.
    NotRunning,
    /// A daemon answered, and something else went wrong.
    Other(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunning => {
                formatter.write_str("no running AugaLens daemon on this session bus")
            }
            Self::Other(message) => formatter.write_str(message),
        }
    }
}

/// Call one control method on the running daemon.  The call is synchronous and
/// never starts a service: a control command must not change the session into
/// one where a daemon exists.
pub fn call(method: &str, parameters: Option<&glib::Variant>) -> Result<glib::Variant, CallError> {
    let connection = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
        .map_err(|error| CallError::Other(format!("cannot reach the session bus: {error}")))?;

    connection
        .call_sync(
            Some(BUS_NAME),
            PATH,
            INTERFACE,
            method,
            parameters,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            5_000,
            None::<&gio::Cancellable>,
        )
        .map_err(explain)
}

/// One out argument, whichever shape GDBus used for it.
///
/// A method with one return value is answered with a one-element tuple on the
/// wire, while a method with several is answered with a tuple of them; this
/// reads the first shape either way, so a CLI flag does not have to know which
/// one a given method has.
pub fn one<T>(value: &glib::Variant) -> Option<T>
where
    T: glib::variant::FromVariant,
{
    value
        .get::<T>()
        .or_else(|| value.get::<(T,)>().map(|(first,)| first))
}

/// Tell "nothing is running" from a real failure: no name owner, and a name
/// owner that exports no control object (a one-shot card, or the daemon on its
/// way out), are both "not running" to a caller.
fn explain(error: glib::Error) -> CallError {
    if let Some(
        gio::DBusError::ServiceUnknown
        | gio::DBusError::NameHasNoOwner
        | gio::DBusError::UnknownObject
        | gio::DBusError::UnknownInterface
        | gio::DBusError::UnknownMethod,
    ) = error.kind::<gio::DBusError>()
    {
        return CallError::NotRunning;
    }

    CallError::Other(error.message().to_owned())
}

#[cfg(test)]
mod tests {
    use gtk4::glib::prelude::ToVariant;

    use super::one;

    #[test]
    fn one_out_argument_reads_a_bare_value_and_a_one_tuple() {
        let bare = true.to_variant();
        let tuple = (true,).to_variant();

        assert_eq!(one::<bool>(&bare), Some(true));
        assert_eq!(one::<bool>(&tuple), Some(true));

        let text = "#ffd166".to_variant();

        assert_eq!(one::<String>(&text).as_deref(), Some("#ffd166"));
        assert_eq!(
            one::<String>(&(String::from("x"),).to_variant()).as_deref(),
            Some("x")
        );
        assert_eq!(one::<bool>(&text), None);
    }
}
