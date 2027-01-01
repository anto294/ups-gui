//! When a change of the power is worth a notification, from one reading to the next.

use crate::i18n::{t, tf};
use crate::nut::{self, Level, UpsData};

/// Failed readings in a row before the loss of communication is notified.
const FAILURES_BEFORE_ALERT: u32 = 3;

// ---------------------------
//   Alert
// ---------------------------
/// A notification to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// What to say, in the language of the session: the first line is the title, what happened; the rest,
    /// where there is any, says more.
    pub text: String,
    /// Whether it cannot wait: the power is out, or the battery is almost empty.
    pub critical: bool,
    /// Whether it stays on screen until the next one takes its place: what is said of a
    /// blackout lasts as long as the blackout does.
    pub lasting: bool,
}

// ---------------------------
//   Conditions
// ---------------------------
/// Good readings in a row without an overload before a new one is told again: a load that swings
/// around the limit is one overload, not many.
const READINGS_BEFORE_AGAIN: u32 = 20;

/// Tells what is wrong with the UPS itself, whatever the power does: a battery to replace, too
/// much load. Apart from `Alerts`, so that neither hides the notice of a blackout.
#[derive(Default)]
pub struct Conditions {
    /// Whether the battery to replace was told: once each time the program runs, and again after a
    /// blackout.
    replace_told: bool,
    /// Good readings left before an overload is told again; 0 when the next one is.
    overload_wait: u32,
}

// ---------------------------
//   Conditions impl
// ---------------------------
impl Conditions {
    /// Takes a reading and gives the notifications it calls for.
    pub fn observe(&mut self, result: &Result<UpsData, String>) -> Vec<Alert> {
        let Ok(data) = result else { return Vec::new() };
        let mut alerts = Vec::new();
        let mut tell = |key: &'static str| {
            alerts.push(Alert {
                text: t(key).to_string(),
                critical: true,
                lasting: false,
            });
        };
        if matches!(data.level(), Level::OnBattery | Level::LowBattery) {
            // The notice of the blackout says it too, and closes the one of before: once the power is back
            // it is for who had not read it.
            self.replace_told = false;
        } else if data.has_flag("RB") && !self.replace_told {
            self.replace_told = true;
            tell("notify.replace_battery");
        }
        if data.has_flag("OVER") {
            if self.overload_wait == 0 {
                tell("notify.overload");
            }
            self.overload_wait = READINGS_BEFORE_AGAIN;
        } else {
            self.overload_wait = self.overload_wait.saturating_sub(1);
        }
        alerts
    }
}

// ---------------------------
//   Contact
// ---------------------------
/// How things stand with the UPS, and with what reads it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Contact {
    /// None was ever seen here: there is none to lose.
    Never,
    /// It answers.
    Heard,
    /// That many readings in a row have failed.
    Failing(u32),
    /// It was said to be lost; so its return is said too.
    Lost,
}

// ---------------------------
//   Alerts
// ---------------------------
/// Decides when to notify, from one reading to the next.
pub struct Alerts {
    /// The level of the last good reading.
    last_level: Level,
    /// How things stand with the UPS.
    contact: Contact,
    /// Whether this blackout was already said to leave little runtime.
    runtime_warned: bool,
    /// Whether the computer has just woken up: see [`Self::woken`].
    just_woken: bool,
}

// ---------------------------
//   Alerts impl
// ---------------------------
impl Alerts {
    /// With nothing seen yet in this run; `known` is whether a UPS was ever seen here before. One that
    /// was not cannot be lost: its guided setup may well be under way.
    pub fn new(known: bool) -> Self {
        Self {
            last_level: Level::Unknown,
            contact: if known { Contact::Heard } else { Contact::Never },
            runtime_warned: false,
            just_woken: false,
        }
    }

    /// Whether the computer has just woken up from a sleep. The driver of the UPS starts again then, or
    /// the network does: what fails meanwhile is no loss, and the UPS is not lost at each sleep.
    pub fn woken(&mut self, just_now: bool) {
        self.just_woken = just_now;
    }

    /// Takes a reading and gives the notification it calls for, if any. On battery, a runtime
    /// that falls to `warn_runtime` minutes or less is notified once; 0 asks for no such warning.
    pub fn observe(&mut self, result: &Result<UpsData, String>, warn_runtime: u32) -> Option<Alert> {
        let alert = |text: String, critical: bool| Alert {
            text,
            critical,
            lasting: false,
        };
        let blackout = |text: String| Alert {
            text,
            critical: true,
            lasting: true,
        };
        match result {
            Ok(d) => {
                let level = match d.level() {
                    // The UPS runs on its battery on purpose: what was said of the power still stands.
                    Level::Testing => self.last_level,
                    level => level,
                };
                let was_lost = self.contact == Contact::Lost;
                let was_on_battery = matches!(self.last_level, Level::OnBattery | Level::LowBattery);
                // Heard again: with the power still out, the notice of the blackout is back on screen.
                let on_battery = || blackout(format!("{}\n{}", t("easy.battery"), d.summary()));
                let low = || blackout(format!("{}\n{}. {}", t("easy.low"), d.summary(), t("easy.low_note")));
                let back = || match level {
                    Level::OnBattery => on_battery(),
                    Level::LowBattery => low(),
                    _ => alert(t("notify.back").to_string(), false),
                };
                let out = if level == self.last_level {
                    was_lost.then(back)
                } else if level == Level::LowBattery {
                    Some(low())
                } else if level == Level::OnBattery && self.last_level != Level::LowBattery {
                    Some(on_battery())
                } else if level == Level::Online && was_on_battery {
                    Some(alert(t("notify.restored").to_string(), false))
                } else if level == Level::Unprotected {
                    Some(alert(format!("{}\n{}", t("easy.unprotected"), d.status_text()), true))
                } else if level == Level::Online && self.last_level == Level::Unprotected {
                    Some(alert(t("notify.protected").to_string(), false))
                } else {
                    was_lost.then(back)
                };
                // Little runtime left is said once in a blackout, and not after a notification
                // of this turn, which says the runtime too.
                let little = d
                    .runtime_secs()
                    .filter(|&secs| level == Level::OnBattery && secs <= u64::from(warn_runtime) * 60);
                let out = match (out, little) {
                    (None, Some(secs)) if !self.runtime_warned => {
                        Some(blackout(tf("notify.runtime_low", &[&nut::duration_text(secs)])))
                    }
                    (out, _) => out,
                };
                self.runtime_warned = match level {
                    Level::OnBattery => self.runtime_warned || little.is_some(),
                    Level::LowBattery => self.runtime_warned,
                    _ => false,
                };
                self.last_level = level;
                self.contact = Contact::Heard;
                out
            }
            Err(_) if self.just_woken => None,
            Err(e) => {
                let failures = match self.contact {
                    Contact::Never | Contact::Lost => return None,
                    Contact::Heard => 1,
                    Contact::Failing(before) => before + 1,
                };
                if failures < FAILURES_BEFORE_ALERT {
                    self.contact = Contact::Failing(failures);
                    return None;
                }
                self.contact = Contact::Lost;
                Some(if matches!(self.last_level, Level::OnBattery | Level::LowBattery) {
                    // It takes the place of the notice of the blackout, which may well go on.
                    blackout(tf("notify.lost_on_battery", &[e]))
                } else {
                    alert(tf("notify.lost", &[e]), false)
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A good reading with that ups.status.
    // A Result, as `observe` takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn data(status: &str) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), status.into());
        Ok(d)
    }

    /// A good reading on battery with that many seconds of runtime left.
    // A Result, as `observe` takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn on_battery(runtime: u32) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), "OB DISCHRG".into());
        d.vars.insert("battery.runtime".into(), runtime.to_string());
        Ok(d)
    }

    #[test]
    fn a_ups_that_comes_back_after_a_sleep_was_not_lost() {
        let mut alerts = Alerts::new(true);
        let lost: Result<UpsData, String> = Err("no answer".into());
        assert_eq!(alerts.observe(&data("OL"), 0), None);
        alerts.woken(true);
        for _ in 0..10 {
            assert_eq!(alerts.observe(&lost, 0), None);
        }
        assert_eq!(alerts.observe(&data("OL"), 0), None);
        // One that does not come back is lost, once the time to do it is over.
        alerts.woken(true);
        assert_eq!(alerts.observe(&lost, 0), None);
        alerts.woken(false);
        let told: Vec<bool> = (0..5).map(|_| alerts.observe(&lost, 0).is_some()).collect();
        assert_eq!(told, [false, false, true, false, false]);
    }

    #[test]
    fn a_ups_never_seen_is_not_lost() {
        let gone: Result<UpsData, String> = Err("no answer".into());
        let lost = |n: &mut Alerts| (0..5).filter(|_| n.observe(&gone, 5).is_some()).count();
        // The icon starts, and the guided setup with it: no UPS, then one.
        let mut first = Alerts::new(false);
        assert_eq!(lost(&mut first), 0);
        assert_eq!(first.observe(&data("OL"), 5), None);
        assert_eq!(lost(&mut first), 1);
        // At another login NUT does not start: that is to be told.
        assert_eq!(lost(&mut Alerts::new(true)), 1);
    }

    #[test]
    fn notifies_on_transitions_only() {
        let mut n = Alerts::new(true);
        assert!(n.observe(&data("OL"), 5).is_none());
        assert!(n.observe(&data("OL CHRG"), 5).is_none());
        let lost = n.observe(&data("OB DISCHRG"), 5).unwrap();
        assert_eq!(lost.text, "The power is out\nOn battery");
        assert!(lost.critical && lost.lasting);
        assert!(n.observe(&data("OB DISCHRG"), 5).is_none());
        let low = n.observe(&data("OB LB"), 5).unwrap();
        assert!(low.text.contains("almost empty") && low.critical && low.lasting);
        let restored = n.observe(&data("OL"), 5).unwrap();
        assert!(restored.text == "The power is back" && !restored.critical && !restored.lasting);

        // Bypass is told when it starts and when it ends, not while it lasts.
        let bypass = n.observe(&data("OL BYPASS"), 5).unwrap();
        assert!(bypass.text == "Your devices are not protected\nOn line, bypass" && bypass.critical);
        assert!(n.observe(&data("OL BYPASS"), 5).is_none());
        assert!(n
            .observe(&data("OL"), 5)
            .unwrap()
            .text
            .contains("protects your devices again"));

        let err = Err("x".to_string());
        assert!(n.observe(&err, 5).is_none());
        assert!(n.observe(&err, 5).is_none());
        assert!(n.observe(&err, 5).unwrap().text.ends_with("lost\nx"));
        assert!(n.observe(&err, 5).is_none());
        assert!(n
            .observe(&data("OL"), 5)
            .unwrap()
            .text
            .contains("Communication with the UPS restored"));
        assert!(n.observe(&data("OL"), 5).is_none());
    }

    #[test]
    fn a_ups_lost_in_a_blackout_is_told_for_as_long_as_it_lasts() {
        let mut n = Alerts::new(true);
        let gone: Result<UpsData, String> = Err("no answer".into());
        assert!(n.observe(&data("OL"), 5).is_none());
        assert!(n.observe(&data("OB DISCHRG"), 5).is_some());
        assert!(n.observe(&gone, 5).is_none() && n.observe(&gone, 5).is_none());
        let lost = n.observe(&gone, 5).unwrap();
        assert!(lost.text.contains("no answer. The power is out"), "{}", lost.text);
        assert!(lost.critical && lost.lasting);
        assert!(n.observe(&gone, 5).is_none());
        // Heard again with the power still out, then with the power back.
        let still = n.observe(&data("OB DISCHRG"), 5).unwrap();
        assert!(still.text.starts_with("The power is out") && still.lasting, "{}", still.text);
        assert_eq!(n.observe(&data("OL"), 5).unwrap().text, "The power is back");
    }

    #[test]
    fn a_calibration_is_no_loss_of_power() {
        let mut n = Alerts::new(true);
        // As the first thing seen, and between two readings on line.
        for status in ["OB CAL DISCHRG", "OL", "OB CAL DISCHRG", "OB CAL LB", "OL CHRG"] {
            assert_eq!(n.observe(&data(status), 5), None, "{status}");
        }
        // The power goes in the middle of one: that is told, and so is its end.
        assert!(n.observe(&data("OB CAL"), 5).is_none());
        assert!(n.observe(&data("OB DISCHRG"), 5).unwrap().text.contains("The power is out"));
        assert!(n.observe(&data("OB CAL"), 5).is_none());
        assert!(n.observe(&data("OL"), 5).unwrap().text.contains("The power is back"));
    }

    #[test]
    fn a_battery_to_replace_and_an_overload_are_told_once_each() {
        let mut c = Conditions::default();
        assert_eq!(c.observe(&data("OL")), []);
        let both = c.observe(&data("OL RB OVER"));
        assert!(
            both[0].text.contains("battery") && both[1].text.contains("too much load"),
            "{both:?}"
        );
        // The load swings around the limit: it is the same overload.
        assert_eq!(c.observe(&data("OL RB")), []);
        assert_eq!(c.observe(&data("OL RB OVER")), []);
        assert_eq!(c.observe(&Err("no answer".into())), []);
        for _ in 0..READINGS_BEFORE_AGAIN {
            assert_eq!(c.observe(&data("OL RB")), []);
        }
        assert_eq!(c.observe(&data("OL OVER")).len(), 1);
    }

    #[test]
    fn a_battery_to_replace_is_told_again_once_a_blackout_is_over() {
        let mut c = Conditions::default();
        // The UPS finds it out in the blackout: its notice is there, and this waits.
        assert_eq!(c.observe(&data("OB DISCHRG RB")), []);
        assert_eq!(c.observe(&data("OB LB RB")), []);
        assert_eq!(c.observe(&data("OL CHRG RB")).len(), 1);
        assert_eq!(c.observe(&data("OL RB")), []);
        assert_eq!(c.observe(&data("OB RB")), []);
        assert_eq!(c.observe(&data("OL RB")).len(), 1);
    }

    #[test]
    fn little_runtime_is_said_once_in_a_blackout() {
        let mut n = Alerts::new(true);
        assert!(n.observe(&data("OL"), 5).is_none());
        assert!(n.observe(&on_battery(900), 5).unwrap().text.starts_with("The power is out"));
        assert!(n.observe(&on_battery(400), 5).is_none());
        let little = n.observe(&on_battery(290), 5).unwrap();
        assert!(little.text.starts_with("About 4 min of battery left\n"));
        assert!(little.critical && little.lasting);
        assert!(n.observe(&on_battery(200), 5).is_none());
        assert!(n.observe(&data("OL"), 5).is_some());

        // The next blackout is warned of again; one that starts with little left says so itself.
        assert!(n.observe(&on_battery(120), 5).unwrap().text.starts_with("The power is out"));
        assert!(n.observe(&on_battery(100), 5).is_none());
        assert!(n.observe(&data("OL"), 5).is_some());

        // Zero asks for no warning.
        assert!(n.observe(&on_battery(900), 0).is_some());
        assert!(n.observe(&on_battery(10), 0).is_none());
    }
}
