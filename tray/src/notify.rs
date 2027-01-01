//! The desktop notifications (org.freedesktop.Notifications), sent on one connection to the
//! session bus that is also listened on: a click on a notification, or on its button, opens the
//! window, or stops the shutdown the notification is the notice of.
//!
//! A thread of its own sends them, one after the other. Who asks for one does not wait for a desktop that
//! takes its time, as it does at login, or that hangs: the loop of the readings has a shutdown to do.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use zbus::blocking::{connection, Connection, Proxy};
use zbus::zvariant::Value;

use crate::config::APP_ID;
use crate::i18n::{capitalized, t};
use crate::launch;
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

/// How long the service has to answer. One that is still starting may show a notification and say so
/// seconds later, and without its number no other could close it.
const ANSWER: Duration = Duration::from_secs(30);

/// How long the program waits for the last notifications as it ends.
const GOODBYE: Duration = Duration::from_secs(2);

/// How many notifications of ours are remembered, to tell their clicks from those of the others.
const REMEMBERED: usize = 32;

/// How many of those that the next one about the power closes.
const REMEMBERED_OUTDATED: usize = 4;

/// The numbers the service gave to the last notifications sent.
static OURS: Mutex<VecDeque<u32>> = Mutex::new(VecDeque::new());

// ---------------------------
//   Errand
// ---------------------------
/// What the thread of the notifications is asked for.
enum Errand {
    /// To send one.
    Send(Note),
    /// To take the lasting one off the screen.
    CloseLasting,
    /// To say so once what was asked for before is done.
    Done(Sender<()>),
}

/// Asks the thread of the notifications for something; the first time it starts.
fn ask(errand: Errand) {
    static ERRANDS: OnceLock<Sender<Errand>> = OnceLock::new();
    let errands = ERRANDS.get_or_init(|| {
        let (sender, errands) = mpsc::channel();
        thread::spawn(move || {
            let mut center = Center::default();
            for errand in errands {
                match errand {
                    Errand::Send(note) => center.send(&note),
                    Errand::CloseLasting => center.close_lasting(),
                    // Who asked may have stopped waiting.
                    Errand::Done(done) => drop(done.send(())),
                }
            }
        });
        sender
    });
    // The thread runs as long as the program.
    let _ = errands.send(errand);
}

// ---------------------------
//   Center
// ---------------------------
/// What is kept from one notification to the next.
#[derive(Default)]
struct Center {
    /// The session bus; None until the first notification, and after a failure.
    conn: Option<Connection>,
    /// The numbers of those that the next one about the power closes: the one before about the power, and
    /// those about the UPS itself that wait for the user to close them. GNOME shows one at a time, and the
    /// next would wait in line behind them.
    outdated: VecDeque<u32>,
    /// The number of the one that stays on screen until then; None when the last one does not.
    lasting: Option<u32>,
}

// ---------------------------
//   Center impl
// ---------------------------
impl Center {
    /// Sends a notification; a failure is only logged, and the next one connects again.
    fn send(&mut self, note: &Note) {
        let conn = match self.conn.take().map_or_else(connect, Ok) {
            Ok(conn) => conn,
            Err(e) => {
                eprintln!("ups-gui: notification not sent: {e}");
                return;
            }
        };
        if note.about.is_power() {
            // Closed, and not replaced: one that takes the place of another is not to be noticed, by the
            // rules. KDE Plasma does not bring it back on screen once the user has put the other aside, and
            // with the notice of a blackout put aside the computer would shut down without a word.
            for id in self.outdated.drain(..) {
                close(&conn, id);
            }
        }
        match notify(&conn, note) {
            Ok(id) => {
                if let Ok(mut ours) = OURS.lock() {
                    remember(&mut ours, id, REMEMBERED);
                }
                self.sent(note, id);
                self.conn = Some(conn);
            }
            Err(e) => eprintln!("ups-gui: notification not sent: {e}"),
        }
    }

    /// Takes the lasting notification off the screen.
    fn close_lasting(&mut self) {
        if let (Some(conn), Some(id)) = (&self.conn, self.lasting.take()) {
            close(conn, id);
        }
    }

    /// Takes note of a notification sent, which the service gave that number.
    fn sent(&mut self, note: &Note, id: u32) {
        if note.about.is_power() {
            self.lasting = note.lasting.then_some(id);
        }
        if note.about.is_power() || note.about == About::Device && note.critical {
            remember(&mut self.outdated, id, REMEMBERED_OUTDATED);
        }
    }
}

/// Adds a number to the last ones, of which there are at most so many.
fn remember(numbers: &mut VecDeque<u32>, id: u32, most: usize) {
    if numbers.len() == most {
        numbers.pop_front();
    }
    numbers.push_back(id);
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
    /// The power: it comes in place of the one before, and opens the window.
    Power,
    /// The computer, about to turn off: as `Power`, with the button that leaves it on.
    Shutdown,
}

// ---------------------------
//   About impl
// ---------------------------
impl About {
    /// Whether it is of the series about the power, each of which comes in place of the one before.
    fn is_power(self) -> bool {
        matches!(self, Self::Power | Self::Shutdown)
    }
}

// ---------------------------
//   Note
// ---------------------------
/// A notification to send.
struct Note {
    /// What it says: the title on the first line, and what there is to add on the next.
    text: String,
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
/// the power: the end of a blackout comes in place of its beginning.
pub fn alert(text: &str, critical: bool, lasting: bool) {
    ask(Errand::Send(Note {
        text: text.to_string(),
        critical,
        lasting,
        about: About::Power,
    }));
}

/// Notifies what is wrong with the UPS itself. It stands beside the notice of a blackout.
pub fn device(text: &str, critical: bool) {
    ask(Errand::Send(Note {
        text: text.to_string(),
        critical,
        lasting: false,
        about: About::Device,
    }));
}

/// Notifies that the computer is about to turn off, with a button to leave it on. It is sent
/// whatever the settings say of the notifications: no computer turns off without a word.
pub fn shutdown(text: &str) {
    ask(Errand::Send(Note {
        text: text.to_string(),
        critical: true,
        lasting: true,
        about: About::Shutdown,
    }));
}

/// Notifies a message of the program itself.
pub fn message(text: &str) {
    ask(Errand::Send(Note {
        text: text.to_string(),
        critical: false,
        lasting: false,
        about: About::Program,
    }));
}

/// Takes the lasting notification off the screen, as the icon ends: no other would come in its place.
pub fn close_lasting() {
    ask(Errand::CloseLasting);
}

/// Waits for what was asked for to be done, as the program is about to end; for a moment, and no more.
pub fn finish() {
    let (done, is_done) = mpsc::channel();
    ask(Errand::Done(done));
    let _ = is_done.recv_timeout(GOODBYE);
}

// ---------------------------
//   connect, close, notify
// ---------------------------
/// Connects to the session bus and starts listening for the clicks on the notifications. Most
/// services tell a click only to the connection that sent the notification: this one.
fn connect() -> zbus::Result<Connection> {
    let conn = connection::Builder::session()?.method_timeout(ANSWER).build()?;
    let signals = Proxy::new(&conn, SERVICE.0, SERVICE.1, SERVICE.2)?.receive_all_signals()?;
    thread::spawn(move || {
        // The token that comes before a click, for the window to come forward, and the notification it is of.
        let mut token: Option<(u32, String)> = None;
        for message in signals {
            let (header, body) = (message.header(), message.body());
            let is = |name: &str| header.member().is_some_and(|member| member == name);
            let Ok((id, word)) = body.deserialize::<(u32, String)>() else {
                continue;
            };
            if is("ActivationToken") {
                token = Some((id, word));
            } else if is("ActionInvoked") {
                let token = token.take().filter(|(of, _)| *of == id);
                clicked(id, &word, token.as_ref().map(|(_, token)| token.as_str()));
            }
        }
    });
    Ok(conn)
}

/// Does what a click on a notification asks for, when it is one of ours.
fn clicked(id: u32, action: &str, token: Option<&str>) {
    let ours = OURS.lock().is_ok_and(|ours| ours.contains(&id));
    if ours && action == STOP_ACTION {
        power::tell(Word::Stop);
    } else if ours && [DEFAULT_ACTION, OPEN_ACTION].contains(&action) {
        tray::open_window("", token);
    }
}

/// Asks the service to close a notification, without waiting for it.
fn close(conn: &Connection, id: u32) {
    let asked = Proxy::new(conn, SERVICE.0, SERVICE.1, SERVICE.2)
        .and_then(|service| service.call_noreply("CloseNotification", &(id,)));
    if let Err(e) = asked {
        eprintln!("ups-gui: notification not closed: {e}");
    }
}

/// Asks the service to show a notification; the answer is the number the service gave it.
fn notify(conn: &Connection, note: &Note) -> zbus::Result<u32> {
    // Its name is said by the desktop: the title is for what happened, and only the body is markup.
    let (title, rest) = note.text.split_once('\n').unwrap_or((&note.text, ""));
    let body = tray::plain(&capitalized(rest));
    let actions = actions(note.about, &launch::desktop());
    let mut hints: HashMap<&str, Value> = HashMap::new();
    hints.insert("urgency", Value::U8(if note.critical { 2 } else { 1 }));
    // The desktop entry: the desktop files the notification under the application.
    hints.insert("desktop-entry", Value::from(APP_ID));
    // No "resident" hint, with which a click would leave a lasting one on screen: GNOME does not show one
    // like that while the window of ups-gui is in front, and the notice of the shutdown was not seen.
    // Never to expire, or for as long as the desktop shows a notification.
    let timeout: i32 = if note.lasting { 0 } else { -1 };
    let reply = conn.call_method(
        Some(SERVICE.0),
        SERVICE.1,
        Some(SERVICE.2),
        "Notify",
        &(t("app.name"), 0_u32, APP_ID, title, body.as_str(), actions, hints, timeout),
    )?;
    reply.body().deserialize()
}

/// The desktops, as XDG_CURRENT_DESKTOP names them, that make a button of what a click does, too.
const CLICK_IS_A_BUTTON: [&str; 2] = ["XFCE", "LXQt"];

/// What a click does, and the button, each with its words. Where the click would be a button too there would be
/// two alike, and it is the button alone.
fn actions(about: About, desktop: &str) -> Vec<&'static str> {
    let open = t("notify.open");
    let button = match about {
        About::Program => return Vec::new(),
        About::Power | About::Device => [OPEN_ACTION, open],
        About::Shutdown => [STOP_ACTION, t("shutdown.stop")],
    };
    let is_button = |name: &str| CLICK_IS_A_BUTTON.iter().any(|button| name.eq_ignore_ascii_case(button));
    if desktop.split(':').any(is_button) {
        button.to_vec()
    } else {
        [[DEFAULT_ACTION, open], button].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_has_one_button() {
        assert_eq!(actions(About::Power, "ubuntu:GNOME"), ["default", "Open", "open", "Open"]);
        assert_eq!(
            actions(About::Shutdown, "KDE"),
            ["default", "Open", "stop", "Do not shut down"]
        );
        assert_eq!(actions(About::Device, "XFCE"), ["open", "Open"]);
        assert_eq!(actions(About::Shutdown, "LXQt"), ["stop", "Do not shut down"]);
        assert_eq!(actions(About::Program, "KDE"), Vec::<&str>::new());
    }

    #[test]
    fn the_next_one_about_the_power_closes_what_it_would_wait_for() {
        let note = |about, critical, lasting| Note {
            text: String::new(),
            critical,
            lasting,
            about,
        };
        let mut center = Center::default();
        center.sent(&note(About::Power, true, true), 7);
        assert_eq!((center.lasting, &center.outdated), (Some(7), &[7].into()));
        // A battery to replace waits to be closed; one that is weaker goes by itself.
        center.sent(&note(About::Device, true, false), 8);
        center.sent(&note(About::Device, false, false), 9);
        center.sent(&note(About::Program, false, false), 10);
        assert_eq!((center.lasting, &center.outdated), (Some(7), &[7, 8].into()));
        center.sent(&note(About::Power, false, false), 11);
        assert_eq!((center.lasting, &center.outdated), (None, &[7, 8, 11].into()));
    }
}
