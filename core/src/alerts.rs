//! When a change of the power is worth a notification, from one reading to the next.

use crate::i18n::{t, tf};
use crate::nut::{Level, UpsData};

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
        }
    }

    /// Takes a reading and gives the notification it calls for, if any.
    pub fn observe(&mut self, result: &Result<UpsData, String>) -> Option<Alert> {
        let alert = |text: String, critical: bool| Alert { text, critical };
        match result {
            Ok(d) => {
                let level = d.level();
                let was_on_battery = matches!(self.last_level, Level::OnBattery | Level::LowBattery);
                let back = || alert(t("notify.back").to_string(), false);
                let out = if level == self.last_level {
                    self.lost_notified.then(back)
                } else if level == Level::LowBattery {
                    Some(alert(tf("notify.low", &[&d.summary()]), true))
                } else if level == Level::OnBattery && self.last_level != Level::LowBattery {
                    Some(alert(tf("notify.on_battery", &[&d.summary()]), true))
                } else if level == Level::Online && was_on_battery {
                    Some(alert(t("notify.restored").to_string(), false))
                } else if level == Level::Unprotected {
                    Some(alert(tf("notify.unprotected", &[&d.status_text()]), true))
                } else if level == Level::Online && self.last_level == Level::Unprotected {
                    Some(alert(t("notify.protected").to_string(), false))
                } else {
                    self.lost_notified.then(back)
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

    #[test]
    fn notifies_on_transitions_only() {
        let mut n = Alerts::new();
        assert!(n.observe(&data("OL")).is_none());
        assert!(n.observe(&data("OL CHRG")).is_none());
        let lost = n.observe(&data("OB DISCHRG")).unwrap();
        assert!(lost.text.contains("Mains power lost") && lost.critical);
        assert!(n.observe(&data("OB DISCHRG")).is_none());
        let low = n.observe(&data("OB LB")).unwrap();
        assert!(low.text.contains("almost empty") && low.critical);
        let restored = n.observe(&data("OL")).unwrap();
        assert!(restored.text.contains("Mains power restored") && !restored.critical);

        // Bypass is told when it starts and when it ends, not while it lasts.
        let bypass = n.observe(&data("OL BYPASS")).unwrap();
        assert!(bypass.text.contains("not protecting your devices: On line, bypass") && bypass.critical);
        assert!(n.observe(&data("OL BYPASS")).is_none());
        assert!(n.observe(&data("OL")).unwrap().text.contains("protects your devices again"));

        let err = Err("x".to_string());
        assert!(n.observe(&err).is_none());
        assert!(n.observe(&err).is_none());
        assert!(n.observe(&err).unwrap().text.contains("lost: x"));
        assert!(n.observe(&err).is_none());
        assert!(n
            .observe(&data("OL"))
            .unwrap()
            .text
            .contains("Communication with the UPS restored"));
        assert!(n.observe(&data("OL")).is_none());
    }
}
