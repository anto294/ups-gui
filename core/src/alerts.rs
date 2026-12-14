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
    /// What to say, in the language of the session.
    pub text: String,
    /// Whether it cannot wait: the power is out, or the battery is almost empty.
    pub critical: bool,
    /// Whether it stays on screen until the next one takes its place: what is said of a
    /// blackout lasts as long as the blackout does.
    pub lasting: bool,
}

// ---------------------------
//   Alerts
// ---------------------------
/// Decides when to notify, from one reading to the next.
pub struct Alerts {
    /// The level of the last good reading.
    last_level: Level,
    /// Failed readings in a row.
    failures: u32,
    /// Whether the loss of communication was notified, so that its end is too.
    lost_notified: bool,
    /// Whether this blackout was already said to leave little runtime.
    runtime_warned: bool,
}

// ---------------------------
//   Alerts impl
// ---------------------------
impl Alerts {
    /// With nothing seen yet.
    pub fn new() -> Self {
        Self {
            last_level: Level::Unknown,
            failures: 0,
            lost_notified: false,
            runtime_warned: false,
        }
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
                let level = d.level();
                let was_on_battery = matches!(self.last_level, Level::OnBattery | Level::LowBattery);
                let back = || alert(t("notify.back").to_string(), false);
                let out = if level == self.last_level {
                    self.lost_notified.then(back)
                } else if level == Level::LowBattery {
                    Some(blackout(tf("notify.low", &[&d.summary()])))
                } else if level == Level::OnBattery && self.last_level != Level::LowBattery {
                    Some(blackout(tf("notify.on_battery", &[&d.summary()])))
                } else if level == Level::Online && was_on_battery {
                    Some(alert(t("notify.restored").to_string(), false))
                } else if level == Level::Unprotected {
                    Some(alert(tf("notify.unprotected", &[&d.status_text()]), true))
                } else if level == Level::Online && self.last_level == Level::Unprotected {
                    Some(alert(t("notify.protected").to_string(), false))
                } else {
                    self.lost_notified.then(back)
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
                self.failures = 0;
                self.lost_notified = false;
                out
            }
            Err(e) => {
                self.failures += 1;
                if self.failures == FAILURES_BEFORE_ALERT && !self.lost_notified {
                    self.lost_notified = true;
                    Some(alert(tf("notify.lost", &[e]), false))
                } else {
                    None
                }
            }
        }
    }
}

// ---------------------------
//   Default for Alerts
// ---------------------------
impl Default for Alerts {
    fn default() -> Self {
        Self::new()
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
    fn notifies_on_transitions_only() {
        let mut n = Alerts::new();
        assert!(n.observe(&data("OL"), 5).is_none());
        assert!(n.observe(&data("OL CHRG"), 5).is_none());
        let lost = n.observe(&data("OB DISCHRG"), 5).unwrap();
        assert!(lost.text.contains("Mains power lost") && lost.critical && lost.lasting);
        assert!(n.observe(&data("OB DISCHRG"), 5).is_none());
        let low = n.observe(&data("OB LB"), 5).unwrap();
        assert!(low.text.contains("almost empty") && low.critical && low.lasting);
        let restored = n.observe(&data("OL"), 5).unwrap();
        assert!(restored.text.contains("Mains power restored") && !restored.critical && !restored.lasting);

        // Bypass is told when it starts and when it ends, not while it lasts.
        let bypass = n.observe(&data("OL BYPASS"), 5).unwrap();
        assert!(bypass.text.contains("not protecting your devices: On line, bypass") && bypass.critical);
        assert!(n.observe(&data("OL BYPASS"), 5).is_none());
        assert!(n
            .observe(&data("OL"), 5)
            .unwrap()
            .text
            .contains("protects your devices again"));

        let err = Err("x".to_string());
        assert!(n.observe(&err, 5).is_none());
        assert!(n.observe(&err, 5).is_none());
        assert!(n.observe(&err, 5).unwrap().text.contains("lost: x"));
        assert!(n.observe(&err, 5).is_none());
        assert!(n
            .observe(&data("OL"), 5)
            .unwrap()
            .text
            .contains("Communication with the UPS restored"));
        assert!(n.observe(&data("OL"), 5).is_none());
    }

    #[test]
    fn little_runtime_is_said_once_in_a_blackout() {
        let mut n = Alerts::new();
        assert!(n.observe(&data("OL"), 5).is_none());
        assert!(n.observe(&on_battery(900), 5).unwrap().text.contains("Mains power lost"));
        assert!(n.observe(&on_battery(400), 5).is_none());
        let little = n.observe(&on_battery(290), 5).unwrap();
        assert_eq!(little.text, "About 4 min of battery left");
        assert!(little.critical && little.lasting);
        assert!(n.observe(&on_battery(200), 5).is_none());
        assert!(n.observe(&data("OL"), 5).is_some());

        // The next blackout is warned of again; one that starts with little left says so itself.
        assert!(n.observe(&on_battery(120), 5).unwrap().text.contains("Mains power lost"));
        assert!(n.observe(&on_battery(100), 5).is_none());
        assert!(n.observe(&data("OL"), 5).is_some());

        // Zero asks for no warning.
        assert!(n.observe(&on_battery(900), 0).is_some());
        assert!(n.observe(&on_battery(10), 0).is_none());
    }
}
