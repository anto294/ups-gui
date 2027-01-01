//! The desktop notifications (org.freedesktop.Notifications), sent on one connection to the
//! session bus that is also listened on: a click on a notification, or on its button, opens the
//! window, or stops the shutdown the notification is the notice of.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use zbus::blocking::{connection, Connection, Proxy};
use zbus::zvariant::Value;

use crate::config::APP_ID;
use crate::i18n::{capitalized, t};
use crate::power::{self, Word};
use crate::tray;

/// The notification service: its name on the bus, its object and its interface.
const SERVICE: (&str, &str, &str) = (
    "org.freedesktop.Notifications",
    "/org/freedesktop/Notifications",
    "org.freedesktop.Notifications",
);

/// The click on the notification itself, as the service names it.
const DEFAULT_ACTION: &str = "default";

/// The button of the notification.
const OPEN_ACTION: &str = "open";

/// The button of the notice of a shutdown, which leaves the computer on.
const STOP_ACTION: &str = "stop";

/// How long the service has to answer. The loop of the readings waits for it, and with it the
/// shutdown: a desktop that hangs must not keep the computer on until the battery is empty.
const ANSWER: Duration = Duration::from_secs(2);

/// How many notifications of ours are remembered, to tell their clicks from those of the others.
const REMEMBERED: usize = 32;

// ---------------------------
//   Center
// ---------------------------
/// What is kept from one notification to the next.
struct Center {
    /// The session bus; None until the first notification, and after a failure.
    conn: Option<Connection>,
    /// The numbers the service gave to the last notifications sent.
    ours: VecDeque<u32>,
    /// The number of the lasting notification on screen, which the next one about the power
    /// takes the place of; 0 for none.
    lasting: u32,
}

/// The one centre of the process.
fn center() -> &'static Mutex<Center> {
    static CENTER: OnceLock<Mutex<Center>> = OnceLock::new();
    CENTER.get_or_init(|| {
        Mutex::new(Center {
            conn: None,
            ours: VecDeque::new(),
            lasting: 0,
        })
    })
}

// ---------------------------
//   About
// ---------------------------
/// What a notification is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum About {
    /// The program itself.
    Program,
    /// The UPS itself, not the power: it opens the window, and takes the place of no other.
    Device,
    /// The power: it takes the place of the lasting one, and opens the window.
    Power,
    /// The computer, about to turn off: as `Power`, with the button that leaves it on.
    Shutdown,
}

// ---------------------------
//   About impl
// ---------------------------
impl About {
    /// Whether it is of the series about the power, each of which takes the place of the one before.
    fn is_power(self) -> bool {
        matches!(self, Self::Power | Self::Shutdown)
    }
}

// ---------------------------
//   Note
// ---------------------------
/// A notification to send.
struct Note<'a> {
    /// What it says: the title on the first line, and what there is to add on the next.
    text: &'a str,
    /// Whether it cannot wait.
    critical: bool,
    /// Whether it stays on screen until another takes its place.
    lasting: bool,
    /// What it is about.
    about: About,
}

// ---------------------------
//   alert, device, shutdown, message
// ---------------------------
/// Notifies what the UPS did. A lasting notification stays on screen until the next one about
/// the power takes its place: the end of a blackout replaces its beginning.
pub fn alert(text: &str, critical: bool, lasting: bool) {
    send(&Note {
        text,
        critical,
        lasting,
        about: About::Power,
    });
}

/// Notifies what is wrong with the UPS itself. It stands beside the notice of a blackout.
pub fn device(text: &str, critical: bool) {
    send(&Note {
        text,
        critical,
        lasting: false,
        about: About::Device,
    });
}

/// Notifies that the computer is about to turn off, with a button to leave it on. It is sent
/// whatever the settings say of the notifications: no computer turns off without a word.
pub fn shutdown(text: &str) {
    send(&Note {
        text,
        critical: true,
        lasting: true,
        about: About::Shutdown,
    });
}

/// Notifies a message of the program itself.
pub fn message(text: &str) {
    send(&Note {
        text,
        critical: false,
        lasting: false,
        about: About::Program,
    });
}

/// Takes the lasting notification off the screen, as the icon ends: no other would take its place.
pub fn close_lasting() {
    let Ok(mut center) = center().lock() else { return };
    let (Some(conn), id) = (center.conn.clone(), center.lasting) else {
        return;
    };
    if id == 0 {
        return;
    }
    center.lasting = 0;
    if let Err(e) = conn.call_method(Some(SERVICE.0), SERVICE.1, Some(SERVICE.2), "CloseNotification", &(id,)) {
        eprintln!("ups-gui: notification not closed: {e}");
    }
}

// ---------------------------
//   send
// ---------------------------
/// Sends a notification; a failure is only logged, and the next one connects again.
fn send(note: &Note) {
    let Ok(mut center) = center().lock() else { return };
    let conn = match &center.conn {
        Some(conn) => conn.clone(),
        None => match connect() {
            Ok(conn) => {
                center.conn = Some(conn.clone());
                conn
            }
            Err(e) => {
                eprintln!("ups-gui: notification not sent: {e}");
                return;
            }
        },
    };
    let replaces = if note.about.is_power() { center.lasting } else { 0 };
    match notify(&conn, note, replaces) {
        Ok(id) => {
            if center.ours.len() == REMEMBERED {
                center.ours.pop_front();
            }
            center.ours.push_back(id);
            if note.about.is_power() {
                center.lasting = if note.lasting { id } else { 0 };
            }
        }
        Err(e) => {
            eprintln!("ups-gui: notification not sent: {e}");
            center.conn = None;
        }
    }
}

/// Connects to the session bus and starts listening for the clicks on the notifications. Most
/// services tell a click only to the connection that sent the notification: this one.
fn connect() -> zbus::Result<Connection> {
    let conn = connection::Builder::session()?.method_timeout(ANSWER).build()?;
    let clicks = Proxy::new(&conn, SERVICE.0, SERVICE.1, SERVICE.2)?.receive_signal("ActionInvoked")?;
    thread::spawn(move || {
        for message in clicks {
            let body = message.body();
            let Ok((id, action)) = body.deserialize::<(u32, String)>() else {
                continue;
            };
            // The lock is let go before the window is opened: opening may notify in turn.
            let ours = center().lock().is_ok_and(|center| center.ours.contains(&id));
            if ours && action == STOP_ACTION {
                power::tell(Word::Stop);
            } else if ours && [DEFAULT_ACTION, OPEN_ACTION].contains(&action.as_str()) {
                tray::open_window("");
            }
        }
    });
    Ok(conn)
}

/// Asks the service to show a notification, in the place of another when `replaces` is not 0;
/// the answer is the number the service gave it.
fn notify(conn: &Connection, note: &Note, replaces: u32) -> zbus::Result<u32> {
    // Its name is said by the desktop: the title is for what happened, and only the body is markup.
    let (title, rest) = note.text.split_once('\n').unwrap_or((note.text, ""));
    let body = tray::plain(&capitalized(rest));
    let open = t("notify.open");
    let actions: Vec<&str> = match note.about {
        About::Program => Vec::new(),
        About::Power | About::Device => vec![DEFAULT_ACTION, open, OPEN_ACTION, open],
        About::Shutdown => vec![DEFAULT_ACTION, open, STOP_ACTION, t("shutdown.stop")],
    };
    let mut hints: HashMap<&str, Value> = HashMap::new();
    hints.insert("urgency", Value::U8(if note.critical { 2 } else { 1 }));
    // The desktop entry: the desktop files the notification under the application.
    hints.insert("desktop-entry", Value::from(APP_ID));
    if note.lasting {
        // A click on its button does not close it: the blackout is not over.
        hints.insert("resident", Value::Bool(true));
    }
    // Never to expire, or for as long as the desktop shows a notification.
    let timeout: i32 = if note.lasting { 0 } else { -1 };
    let reply = conn.call_method(
        Some(SERVICE.0),
        SERVICE.1,
        Some(SERVICE.2),
        "Notify",
        &(t("app.name"), replaces, APP_ID, title, body.as_str(), actions, hints, timeout),
    )?;
    reply.body().deserialize()
}
