//! The trial of the shutdown, asked from the settings: the notice, the countdown, its button and
//! the permission of the system, all as in a blackout; the computer is not turned off.

use std::time::{Duration, Instant};

use crate::config::ShutdownAction;
use crate::i18n::{t, tf};
use crate::power;

/// Seconds from the notice of the trial to its end.
const DELAY: u64 = 10;

// ---------------------------
//   Trial
// ---------------------------
/// A trial under way.
pub struct Trial {
    /// How the computer would turn off.
    action: ShutdownAction,
    /// When the countdown ends.
    end: Instant,
}

// ---------------------------
//   Trial impl
// ---------------------------
impl Trial {
    /// Starts one, with the notice to give.
    pub fn start(action: ShutdownAction) -> (Self, String) {
        let end = Instant::now() + Duration::from_secs(DELAY);
        let notice = match action {
            ShutdownAction::PowerOff => tf("trial.off_in", &[&DELAY]),
            ShutdownAction::Hibernate => tf("trial.hibernates_in", &[&DELAY]),
        };
        (Self { action, end }, notice)
    }

    /// Whether the countdown is over.
    pub fn is_over(&self) -> bool {
        Instant::now() >= self.end
    }

    /// How it went, asking the system what it would have let ups-gui do; an error when the
    /// computer would have stayed on.
    pub fn outcome(&self) -> Result<String, String> {
        outcome(self.action, power::permission)
    }
}

// ---------------------------
//   outcome
// ---------------------------
/// What would have happened, by what the system answers on each way to turn off.
fn outcome(action: ShutdownAction, permission: impl Fn(ShutdownAction) -> Result<(), String>) -> Result<String, String> {
    let refused = match action {
        ShutdownAction::PowerOff => None,
        ShutdownAction::Hibernate => match permission(action) {
            Ok(()) => return Ok(t("trial.hibernates").to_string()),
            Err(why) => Some(why),
        },
    };
    match (permission(ShutdownAction::PowerOff), refused) {
        (Ok(()), None) => Ok(t("trial.off").to_string()),
        (Ok(()), Some(why)) => Ok(tf("trial.off_instead", &[&why])),
        (Err(why), _) => Err(tf("trial.failed", &[&why])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trial_says_what_would_have_happened() {
        let (off, hibernate) = (ShutdownAction::PowerOff, ShutdownAction::Hibernate);
        let no = || Err("no room".to_string());
        assert_eq!(outcome(off, |_| Ok(())).as_deref(), Ok(t("trial.off")));
        assert_eq!(outcome(hibernate, |_| Ok(())).as_deref(), Ok(t("trial.hibernates")));
        let instead = outcome(hibernate, |way| if way == hibernate { no() } else { Ok(()) }).unwrap();
        assert!(instead.contains("no room"), "{instead}");
        assert!(outcome(off, |_| no()).unwrap_err().contains("no room"));
        assert!(outcome(hibernate, |_| no()).is_err());
    }

    #[test]
    fn the_trial_lasts_as_long_as_its_notice_says() {
        let (mut trial, notice) = Trial::start(ShutdownAction::PowerOff);
        assert!(notice.contains("10"), "{notice}");
        assert!(!trial.is_over());
        trial.end = Instant::now();
        assert!(trial.is_over());
    }
}
