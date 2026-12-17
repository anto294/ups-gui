//! The power saver of the system, held while the UPS is on battery so that the battery lasts
//! longer: power-profiles-daemon, or the stand-in of TuneD, which takes the same requests.
//!
//! The profile of the user is never changed. The service is asked to hold another one over it,
//! and lets go of it by itself when ups-gui ends, however it ends. A profile chosen by hand
//! during a blackout ends the hold too, and is left alone until the next one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use zbus::blocking::{connection, Connection};
use zbus::zvariant::OwnedValue;

use crate::config::APP_ID;
use crate::i18n::{t, tf};
use crate::nut::UpsData;

/// The service of the power profiles: its name on the system bus, its object and its interface.
const PROFILES: (&str, &str, &str) = (
    "org.freedesktop.UPower.PowerProfiles",
    "/org/freedesktop/UPower/PowerProfiles",
    "org.freedesktop.UPower.PowerProfiles",
);

/// The profile held in a blackout, by the name the service has for it.
const POWER_SAVER: &str = "power-saver";

/// How long the service has to answer: changing a profile may take it some seconds.
const ANSWER: Duration = Duration::from_secs(20);

// ---------------------------
//   Saver
// ---------------------------
/// Holds the power saver on a thread of its own: a service that is slow to answer must not keep
/// the readings, and a shutdown with them, waiting.
pub struct Saver {
    /// What each reading asks: whether to save power.
    asks: Sender<bool>,
    /// Whether the power saver is held.
    held: Arc<AtomicBool>,
    /// What the last reading that came asked.
    blackout: bool,
}

// ---------------------------
//   Saver impl
// ---------------------------
impl Saver {
    /// Starts the thread; nothing is asked of the system until there is a blackout.
    pub fn new() -> Self {
        let (asks, asked) = mpsc::channel();
        let held = Arc::new(AtomicBool::new(false));
        let shown = Arc::clone(&held);
        thread::spawn(move || serve(&asked, &mut Hold::new(System::default()), &shown));
        Self {
            asks,
            held,
            blackout: false,
        }
    }

    /// Takes a reading, and whether the settings want power saved in a blackout.
    pub fn observe(&mut self, result: &Result<UpsData, String>, wanted: bool) {
        self.blackout = blackout(result).unwrap_or(self.blackout);
        let _ = self.asks.send(wanted && self.blackout);
    }

    /// Whether the power saver is held now.
    pub fn saving(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }
}

/// Whether a reading tells of a blackout; None when it did not come, which says nothing of the
/// power. A calibration runs the battery down too, with the power there.
fn blackout(result: &Result<UpsData, String>) -> Option<bool> {
    let data = result.as_ref().ok()?;
    Some(data.has_flag("OB") && !data.has_flag("CAL"))
}

/// Answers the readings until they end. Of those that came during a slow answer only the last counts.
fn serve<P: Profiles>(asked: &Receiver<bool>, hold: &mut Hold<P>, shown: &AtomicBool) {
    while let Ok(first) = asked.recv() {
        let wanted = asked.try_iter().last().unwrap_or(first);
        shown.store(hold.turn(wanted), Ordering::Relaxed);
    }
}

// ---------------------------
//   Hold
// ---------------------------
/// Where the hold is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Not asked for.
    Off,
    /// Held.
    Held,
    /// Refused, or ended by a profile chosen by hand: not asked again until the power is back.
    LeftAlone,
}

/// The hold of the power saver, one per blackout.
struct Hold<P> {
    /// The service that holds it.
    profiles: P,
    /// Where it is.
    state: State,
}

// ---------------------------
//   Hold impl
// ---------------------------
impl<P: Profiles> Hold<P> {
    /// Nothing held yet.
    fn new(profiles: P) -> Self {
        Self {
            profiles,
            state: State::Off,
        }
    }

    /// Takes whether power is to be saved now; gives whether it is.
    fn turn(&mut self, wanted: bool) -> bool {
        self.state = match (wanted, self.state) {
            (true, State::Off) => match self.profiles.hold() {
                Ok(()) => State::Held,
                Err(e) => {
                    // No matter for a notification: the blackout has its own, and many computers
                    // have no such service.
                    eprintln!("ups-gui: {}", tf("saver.failed", &[&e]));
                    State::LeftAlone
                }
            },
            (true, State::Held) if !self.profiles.still_held() => State::LeftAlone,
            (true, state) => state,
            (false, state) => {
                if state == State::Held {
                    self.profiles.release();
                }
                State::Off
            }
        };
        self.state == State::Held
    }
}

// ---------------------------
//   Profiles
// ---------------------------
/// What is asked of the service of the power profiles; the tests have one of their own.
trait Profiles {
    /// Holds the power saver, or says why it cannot.
    fn hold(&mut self) -> Result<(), String>;
    /// Whether the hold is still there.
    fn still_held(&self) -> bool;
    /// Lets go of it.
    fn release(&mut self);
}

/// The service on the system bus.
#[derive(Default)]
struct System {
    /// The connection the hold was asked on, and the number of the hold: the service ends it when
    /// the connection does.
    held: Option<(Connection, u32)>,
}

// ---------------------------
//   Profiles for System
// ---------------------------
impl Profiles for System {
    fn hold(&mut self) -> Result<(), String> {
        let held = || -> zbus::Result<(Connection, u32)> {
            let conn = connection::Builder::system()?.method_timeout(ANSWER).build()?;
            let request = (POWER_SAVER, t("saver.reason"), APP_ID);
            let cookie = conn
                .call_method(Some(PROFILES.0), PROFILES.1, Some(PROFILES.2), "HoldProfile", &request)?
                .body()
                .deserialize()?;
            Ok((conn, cookie))
        };
        self.held = Some(held().map_err(|e| e.to_string())?);
        Ok(())
    }

    fn still_held(&self) -> bool {
        let Some((conn, _)) = &self.held else {
            return false;
        };
        let holds = conn
            .call_method(
                Some(PROFILES.0),
                PROFILES.1,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(PROFILES.2, "ActiveProfileHolds"),
            )
            .and_then(|reply| reply.body().deserialize::<OwnedValue>())
            .and_then(|value| Ok(Vec::<HashMap<String, OwnedValue>>::try_from(value)?));
        // With no answer, nothing says it ended.
        holds.map_or(true, |holds| {
            holds
                .iter()
                .filter_map(|hold| hold.get("ApplicationId"))
                .any(|id| id.downcast_ref::<&str>().is_ok_and(|id| id == APP_ID))
        })
    }

    fn release(&mut self) {
        if let Some((conn, cookie)) = self.held.take() {
            // An error is of no consequence: the hold ends with the connection, here.
            let _ = conn.call_method(Some(PROFILES.0), PROFILES.1, Some(PROFILES.2), "ReleaseProfile", &(cookie,));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A service that counts what it is asked.
    #[derive(Default)]
    struct Fake {
        refuses: bool,
        held: bool,
        asked: u32,
        released: u32,
    }

    impl Profiles for Fake {
        fn hold(&mut self) -> Result<(), String> {
            self.asked += 1;
            self.held = !self.refuses;
            if self.refuses {
                Err("no such service".into())
            } else {
                Ok(())
            }
        }

        fn still_held(&self) -> bool {
            self.held
        }

        fn release(&mut self) {
            self.held = false;
            self.released += 1;
        }
    }

    /// Whether a reading with that state is a blackout.
    fn told(status: &str) -> Option<bool> {
        let mut data = UpsData::default();
        data.vars.insert("ups.status".into(), status.into());
        blackout(&Ok(data))
    }

    #[test]
    fn only_a_reading_on_battery_is_a_blackout() {
        assert_eq!(told("OB DISCHRG"), Some(true));
        assert_eq!(told("OB LB"), Some(true));
        assert_eq!(told("OL CHRG"), Some(false));
        assert_eq!(told("OFF"), Some(false));
        assert_eq!(told("OB CAL"), Some(false));
        assert_eq!(blackout(&Err("no answer".into())), None);
    }

    #[test]
    fn the_power_saver_is_held_once_and_let_go_when_the_power_is_back() {
        let mut hold = Hold::new(Fake::default());
        assert!(!hold.turn(false));
        assert_eq!(hold.profiles.asked, 0);
        assert!(hold.turn(true));
        assert!(hold.turn(true));
        assert_eq!((hold.profiles.asked, hold.profiles.released), (1, 0));
        assert!(!hold.turn(false));
        assert!(!hold.turn(false));
        assert_eq!((hold.profiles.asked, hold.profiles.released), (1, 1));
        // The next blackout.
        assert!(hold.turn(true));
        assert_eq!(hold.profiles.asked, 2);
    }

    #[test]
    fn a_profile_chosen_by_hand_is_left_alone_until_the_next_blackout() {
        let mut hold = Hold::new(Fake::default());
        assert!(hold.turn(true));
        hold.profiles.held = false;
        assert!(!hold.turn(true));
        assert!(!hold.turn(true));
        assert!(!hold.turn(false));
        assert_eq!((hold.profiles.asked, hold.profiles.released), (1, 0));
        assert!(hold.turn(true));
    }

    #[test]
    fn a_system_without_the_service_is_asked_once_per_blackout() {
        let mut hold = Hold::new(Fake {
            refuses: true,
            ..Fake::default()
        });
        assert!(!hold.turn(true));
        assert!(!hold.turn(true));
        assert_eq!(hold.profiles.asked, 1);
        assert!(!hold.turn(false));
        assert!(!hold.turn(true));
        assert_eq!((hold.profiles.asked, hold.profiles.released), (2, 0));
    }

    #[test]
    fn of_the_readings_that_waited_only_the_last_counts() {
        let (asks, asked) = mpsc::channel();
        for wanted in [true, false, true] {
            asks.send(wanted).expect("the other end is here");
        }
        drop(asks);
        let shown = AtomicBool::new(false);
        let mut hold = Hold::new(Fake::default());
        serve(&asked, &mut hold, &shown);
        assert!(shown.load(Ordering::Relaxed));
        assert_eq!((hold.profiles.asked, hold.profiles.released), (1, 0));
    }
}
