//! Turning this computer off, or hibernating it, through logind, and what the user asks of it: to
//! leave it on, or to try the shutdown.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use zbus::blocking::{connection, Connection};

use crate::config::ShutdownAction;
use crate::i18n::{t, tf};

/// The manager of logind: its name on the system bus, its object and its interface.
const LOGIND: (&str, &str, &str) = (
    "org.freedesktop.login1",
    "/org/freedesktop/login1",
    "org.freedesktop.login1.Manager",
);

/// How long logind has to answer, before the request is taken as failed and is made again later.
const ANSWER: Duration = Duration::from_secs(10);

/// The error of a request that needs a password, when none may be asked.
const PASSWORD_NEEDED: &str = "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired";

/// Where the words of the user are sent: from the panel of the icon, from the button of the notice
/// and from the window, each on a thread of its own, to the loop of the readings.
static WORDS: Mutex<Option<Sender<Word>>> = Mutex::new(None);

// ---------------------------
//   Word
// ---------------------------
/// What the user asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// To leave the computer on.
    Stop,
    /// To try the shutdown, without turning the computer off.
    Try(ShutdownAction),
    /// To end the icon, from the menu of the window, once asked.
    Quit,
    /// To read the settings again at once, changed by the panel of Plasma.
    Reload,
}

// ---------------------------
//   Words
// ---------------------------
/// The receiving end of `tell`.
pub struct Words(Receiver<Word>);

// ---------------------------
//   Words impl
// ---------------------------
impl Words {
    /// Starts taking the words of the user; the one receiver of the process.
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        if let Ok(mut words) = WORDS.lock() {
            *words = Some(sender);
        }
        Self(receiver)
    }

    /// What the user asked and was not taken yet, the first of it; it does not wait.
    pub fn heard(&self) -> Option<Word> {
        self.0.try_recv().ok()
    }

    /// Waits that long, or until the user asks something: what they ask.
    pub fn wait(&self, pause: Duration) -> Option<Word> {
        match self.0.recv_timeout(pause) {
            Ok(word) => Some(word),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(pause);
                None
            }
        }
    }
}

// ---------------------------
//   tell
// ---------------------------
/// The user asks something.
pub fn tell(word: Word) {
    if let Ok(words) = WORDS.lock() {
        if let Some(sender) = &*words {
            let _ = sender.send(word);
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

/// Asks logind for one of its ways to turn the computer off, as the desktop itself does: logind
/// ends the sessions and the services in order. It asks no password: where one is needed, with another user logged in for example,
/// or where a program is holding the shutdown back, the answer is why it is refused.
fn ask(method: &str) -> Result<(), String> {
    let interactive = false;
    system_bus()
        .and_then(|conn| conn.call_method(Some(LOGIND.0), LOGIND.1, Some(LOGIND.2), method, &(interactive,)))
        .map(|_| ())
        .map_err(|e| refusal(&e))
}

/// The system bus, for calls that end even when no one answers.
fn system_bus() -> zbus::Result<Connection> {
    connection::Builder::system()?.method_timeout(ANSWER).build()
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
//   permission
// ---------------------------
/// Whether logind would turn the computer off that way if it was asked now, or why it would not.
pub fn permission(action: ShutdownAction) -> Result<(), String> {
    let method = match action {
        ShutdownAction::PowerOff => "CanPowerOff",
        ShutdownAction::Hibernate => "CanHibernate",
    };
    let answer: String = system_bus()
        .and_then(|conn| conn.call_method(Some(LOGIND.0), LOGIND.1, Some(LOGIND.2), method, &()))
        .and_then(|reply| reply.body().deserialize())
        .map_err(|e| refusal(&e))?;
    allowed(&answer)
}

/// What an answer of logind means: "yes", "no", "na" for what the computer cannot do,
/// "challenge" for a password, and the newer ones for a program that holds the shutdown back.
fn allowed(answer: &str) -> Result<(), String> {
    let why = match answer {
        "yes" => return Ok(()),
        "na" => "trial.not_available",
        "challenge" => "shutdown.password",
        _ if answer.contains("inhibit") => "trial.held_back",
        _ => "trial.not_allowed",
    };
    Err(t(why).to_string())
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
        let words = Words::new();
        assert_eq!(words.wait(Duration::from_millis(1)), None);
        assert_eq!(words.heard(), None);
        tell(Word::Reload);
        tell(Word::Stop);
        tell(Word::Try(ShutdownAction::Hibernate));
        // Asked while no one waited, it is not lost.
        assert_eq!(words.heard(), Some(Word::Reload));
        assert_eq!(words.wait(Duration::from_secs(60)), Some(Word::Stop));
        assert_eq!(
            words.wait(Duration::from_secs(60)),
            Some(Word::Try(ShutdownAction::Hibernate))
        );
        assert_eq!(words.wait(Duration::from_millis(1)), None);
    }

    #[test]
    fn only_a_yes_of_the_system_is_a_permission() {
        assert_eq!(allowed("yes"), Ok(()));
        assert_eq!(allowed("challenge").unwrap_err(), t("shutdown.password"));
        assert_eq!(allowed("na").unwrap_err(), t("trial.not_available"));
        assert_eq!(allowed("inhibitor-blocked").unwrap_err(), t("trial.held_back"));
        assert_eq!(allowed("no").unwrap_err(), t("trial.not_allowed"));
    }
}
