//! Turning this computer off, or hibernating it, through logind, and the user's word to leave it on.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use zbus::blocking::Connection;

use crate::config::ShutdownAction;
use crate::i18n::{t, tf};

/// The manager of logind: its name on the system bus, its object and its interface.
const LOGIND: (&str, &str, &str) = (
    "org.freedesktop.login1",
    "/org/freedesktop/login1",
    "org.freedesktop.login1.Manager",
);

/// The error of a request that needs a password, when none may be asked.
const PASSWORD_NEEDED: &str = "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired";

/// Where the word to leave the computer on is sent: from the panel of the icon and from the
/// button of the notice, each on a thread of its own, to the loop of the readings.
static STOP: Mutex<Option<Sender<()>>> = Mutex::new(None);

// ---------------------------
//   Stops
// ---------------------------
/// The receiving end of `stop`.
pub struct Stops(Receiver<()>);

// ---------------------------
//   Stops impl
// ---------------------------
impl Stops {
    /// Starts taking the word of the user; the one receiver of the process.
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        if let Ok(mut stop) = STOP.lock() {
            *stop = Some(sender);
        }
        Self(receiver)
    }

    /// Waits that long, or until the user asks to leave the computer on: true for that.
    pub fn wait(&self, pause: Duration) -> bool {
        match self.0.recv_timeout(pause) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(pause);
                false
            }
        }
    }
}

// ---------------------------
//   stop
// ---------------------------
/// The user asks to leave the computer on.
pub fn stop() {
    if let Ok(stop) = STOP.lock() {
        if let Some(sender) = &*stop {
            let _ = sender.send(());
        }
    }
}

// ---------------------------
//   turn_off
// ---------------------------
/// Turns the computer off as the user chose. One that cannot hibernate shuts down: the battery
/// does not wait for another way to be found.
pub fn turn_off(action: ShutdownAction) -> Result<(), String> {
    if action == ShutdownAction::Hibernate {
        match ask("Hibernate") {
            Ok(()) => return Ok(()),
            Err(e) => eprintln!("ups-gui: {}", tf("shutdown.no_hibernate", &[&e])),
        }
    }
    ask("PowerOff")
}

/// Asks logind for one of its ways to turn the computer off, as the desktop itself does: logind ends the sessions and the services
/// in order. It asks no password: where one is needed, with another user logged in for example,
/// or where a program is holding the shutdown back, the answer is why it is refused.
fn ask(method: &str) -> Result<(), String> {
    let interactive = false;
    Connection::system()
        .and_then(|conn| conn.call_method(Some(LOGIND.0), LOGIND.1, Some(LOGIND.2), method, &(interactive,)))
        .map(|_| ())
        .map_err(|e| refusal(&e))
}

/// Why logind refused, in words for the user.
fn refusal(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, _, _) if name.as_str() == PASSWORD_NEEDED => t("shutdown.password").to_string(),
        zbus::Error::MethodError(_, Some(text), _) => text.clone(),
        _ => error.to_string(),
    }
}

// ---------------------------
//   Wakes
// ---------------------------
/// How much further than the clock of the program the one of the wall may go between two readings,
/// before it is taken for a sleep of the computer.
const SLEPT: Duration = Duration::from_secs(20);

/// Tells when the computer slept between two readings: the clock of the program stops with it, the
/// one of the wall does not.
pub struct Wakes {
    /// The two clocks at the last reading.
    last: (Instant, SystemTime),
}

// ---------------------------
//   Wakes impl
// ---------------------------
impl Wakes {
    /// Starts now.
    pub fn new() -> Self {
        Self {
            last: (Instant::now(), SystemTime::now()),
        }
    }

    /// Whether the computer slept since the last call.
    pub fn slept(&mut self) -> bool {
        let now = (Instant::now(), SystemTime::now());
        let last = std::mem::replace(&mut self.last, now);
        let wall = now.1.duration_since(last.1).unwrap_or_default();
        wall > now.0.duration_since(last.0) + SLEPT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleep_is_the_clock_of_the_wall_gone_further() {
        let mut wakes = Wakes::new();
        assert!(!wakes.slept());
        wakes.last.1 -= Duration::from_secs(3600);
        assert!(wakes.slept());
        assert!(!wakes.slept());
        // A clock set back is no sleep.
        wakes.last.1 += Duration::from_secs(3600);
        assert!(!wakes.slept());
    }

    #[test]
    fn the_word_of_the_user_cuts_the_wait_short() {
        let stops = Stops::new();
        assert!(!stops.wait(Duration::from_millis(1)));
        stop();
        assert!(stops.wait(Duration::from_secs(60)));
        assert!(!stops.wait(Duration::from_millis(1)));
    }
}
