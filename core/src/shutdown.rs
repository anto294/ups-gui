//! When this computer turns itself off in a blackout: at a charge of the battery, or when NUT
//! orders it (FSD). Never with the UPS on mains power, whatever else it says. What is decided here the tray icon does, after a countdown the user can stop.

use std::process::Command;

use crate::config::{self, Config, ShutdownWhen};
use crate::i18n::{t, tf};
use crate::nut::{self, UpsData};

/// Seconds of a server gone silent, its battery almost empty at the last reading, after which the
/// order is taken as given: the server went off before its word came through.
const SILENCE: u64 = 15;

/// Seconds before a shutdown that failed is tried again.
const RETRY: u64 = 15;

/// The longest pause between two readings while this computer is to turn itself off in a
/// blackout, in seconds: on mains power, and on battery.
const PAUSES: (u64, u64) = (10, 2);

// ---------------------------
//   Reason
// ---------------------------
/// Why the computer turns off, from the least pressing: one the user stopped does not come back
/// in the same blackout, a more pressing one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// The battery is down to the charge chosen.
    Charge,
    /// The UPS says the battery is almost empty.
    Low,
    /// NUT ordered every computer of the UPS to turn off (FSD): the UPS is about to cut its output.
    Ordered,
}

// ---------------------------
//   Reason impl
// ---------------------------
impl Reason {
    /// Seconds from the notice to the shutdown: the less there are, the more pressing it is.
    fn delay(self) -> u64 {
        match self {
            Self::Charge => 30,
            Self::Low => 10,
            Self::Ordered => 5,
        }
    }

    /// The notice of the shutdown, that many seconds before it.
    fn notice(self, charge: Option<u8>, seconds: u64) -> String {
        match (self, charge) {
            (Self::Charge, Some(charge)) => tf("shutdown.at_charge", &[&charge, &seconds]),
            (Self::Charge, None) | (Self::Low, _) => tf("shutdown.at_low", &[&seconds]),
            (Self::Ordered, _) => tf("shutdown.at_order", &[&seconds]),
        }
    }
}

// ---------------------------
//   Step
// ---------------------------
/// What a reading calls for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing new.
    Idle,
    /// The countdown started, or a more pressing reason made it shorter: the notice to give.
    Announce(String),
    /// The countdown ended before its time, the reason being gone: the power is back.
    CalledOff,
    /// The time is up: the computer turns off now.
    Now,
}

// ---------------------------
//   Keeper
// ---------------------------
/// Decides when the computer turns off, from one reading to the next. Times are seconds of a
/// clock that only goes forward.
#[derive(Default)]
pub struct Keeper {
    /// The reason of the last reading, which stands while the readings fail.
    reason: Option<Reason>,
    /// The countdown: its reason, and when it ends.
    countdown: Option<(Reason, u64)>,
    /// The most pressing reason the user stopped; None once there is no reason any more.
    stopped: Option<Reason>,
    /// Whether the last good reading was on battery.
    on_battery: bool,
    /// Whether the last good reading had the battery almost empty.
    almost_empty: bool,
    /// When the readings started to fail.
    silent_since: Option<u64>,
}

// ---------------------------
//   Keeper impl
// ---------------------------
impl Keeper {
    /// Takes a reading, at a time, and says what it calls for.
    pub fn observe(&mut self, result: &Result<UpsData, String>, cfg: &Config, now: u64) -> Step {
        self.reason = self.reason_now(result, cfg, now);
        let Some(reason) = self.reason else {
            self.stopped = None;
            return if self.countdown.take().is_some() {
                Step::CalledOff
            } else {
                Step::Idle
            };
        };
        if self.stopped >= Some(reason) {
            return Step::Idle;
        }
        let end = now + reason.delay();
        let end = match self.countdown {
            Some((before, end)) if before >= reason => {
                if now < end {
                    return Step::Idle;
                }
                self.countdown = Some((before, now + RETRY));
                return Step::Now;
            }
            Some((_, before)) => before.min(end),
            None => end,
        };
        self.countdown = Some((reason, end));
        let charge = result.as_ref().ok().and_then(UpsData::charge_percent);
        Step::Announce(reason.notice(charge, end.saturating_sub(now)))
    }

    /// The reason to turn off there is now, if any.
    fn reason_now(&mut self, result: &Result<UpsData, String>, cfg: &Config, now: u64) -> Option<Reason> {
        if cfg.shutdown == ShutdownWhen::Never {
            let stopped = self.countdown;
            *self = Self {
                countdown: stopped,
                ..Self::default()
            };
            return None;
        }
        let Ok(data) = result else {
            let since = *self.silent_since.get_or_insert(now);
            if self.almost_empty && now.saturating_sub(since) >= SILENCE {
                return self.reason.max(Some(Reason::Low));
            }
            return self.reason;
        };
        self.silent_since = None;
        self.on_battery = data.has_flag("OB");
        // While it calibrates itself a UPS runs on its battery on purpose, with the power there.
        let blackout = self.on_battery && !data.has_flag("CAL");
        self.almost_empty = blackout && data.has_flag("LB");
        // Only on battery: upsd keeps the order until it is started again, and one left there by a
        // blackout gone by would turn the computer off at every start.
        if self.on_battery && data.has_flag("FSD") {
            return Some(Reason::Ordered);
        }
        if !blackout || cfg.shutdown != ShutdownWhen::Charge {
            return None;
        }
        if self.almost_empty {
            return Some(Reason::Low);
        }
        data.number("battery.charge")
            .filter(|charge| *charge <= f64::from(cfg.shutdown_charge))
            .map(|_| Reason::Charge)
    }

    /// Stops the countdown, as the user asked; false when there was none.
    pub fn stop(&mut self) -> bool {
        match self.countdown.take() {
            Some((reason, _)) => {
                self.stopped = self.stopped.max(Some(reason));
                true
            }
            None => false,
        }
    }

    /// Whether the countdown runs.
    pub fn counting(&self) -> bool {
        self.countdown.is_some()
    }

    /// The seconds to wait before the next reading. The interval of the settings may be of
    /// minutes: too long for who has to turn the computer off in time.
    pub fn pause(&self, cfg: &Config) -> u64 {
        let interval = cfg.interval.clamp(1, 300);
        if self.counting() {
            1
        } else if cfg.shutdown == ShutdownWhen::Never {
            interval
        } else if self.on_battery {
            interval.min(PAUSES.1)
        } else {
            interval.min(PAUSES.0)
        }
    }
}

// ---------------------------
//   Readiness
// ---------------------------
/// What there is on this computer to turn it off in a blackout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readiness {
    /// Whether upsmon runs: the part of NUT that does it.
    pub upsmon: bool,
    /// Whether the tray icon of ups-gui runs: it does it when the settings ask so.
    pub icon: bool,
    /// Whether the tray icon starts at login: without it, after a restart nothing does it.
    pub autostart: bool,
    /// Whether the system lets this session turn the computer off; None when it does not say.
    pub allowed: Option<bool>,
}

// ---------------------------
//   Readiness impl
// ---------------------------
impl Readiness {
    /// How this computer is now; whether it is allowed is asked apart, by `allowed`.
    pub fn now(allowed: Option<bool>) -> Self {
        Self {
            upsmon: nut::upsmon_running(),
            icon: config::lock_held(config::TRAY_LOCK),
            autostart: config::autostart_enabled(),
            allowed,
        }
    }

    /// Whether this computer turns off by itself, in a few words.
    pub fn text(self, cfg: &Config) -> String {
        match cfg.shutdown {
            ShutdownWhen::Charge if self.icon => tf("shutdown.on_charge", &[&cfg.shutdown_charge]),
            ShutdownWhen::Fsd if self.icon => t("shutdown.on_fsd").to_string(),
            _ if self.upsmon => t("shutdown.on").to_string(),
            _ => t("shutdown.off").to_string(),
        }
    }

    /// What would keep this computer from turning off in time; empty when nothing would.
    pub fn warning(self, cfg: &Config, data: &UpsData) -> String {
        let key = match cfg.shutdown {
            // upsmon does it, whatever is of ups-gui.
            _ if self.upsmon => return String::new(),
            ShutdownWhen::Never => "shutdown.warning",
            _ if !self.icon => "shutdown.no_icon",
            _ if self.allowed == Some(false) => "shutdown.not_allowed",
            // The order is given by the upsmon of the computer upsd runs on.
            ShutdownWhen::Fsd if cfg.is_local() => "shutdown.no_order",
            ShutdownWhen::Charge if data.number("battery.charge").is_none() => "shutdown.no_charge",
            _ if !self.autostart => "shutdown.no_autostart",
            _ => return String::new(),
        };
        t(key).to_string()
    }
}

// ---------------------------
//   allowed
// ---------------------------
/// Whether the system lets this session turn the computer off with no password, as logind says;
/// None when it cannot be asked. busctl comes with logind, and spares the windows a D-Bus library.
pub fn allowed() -> Option<bool> {
    let output = Command::new("busctl")
        .args(["--system", "call", "org.freedesktop.login1", "/org/freedesktop/login1"])
        .args(["org.freedesktop.login1.Manager", "CanPowerOff"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).contains("\"yes\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A good reading with that ups.status and that charge.
    // A Result, as `observe` takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn data(status: &str, charge: u8) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), status.into());
        d.vars.insert("battery.charge".into(), charge.to_string());
        Ok(d)
    }

    /// The settings with that choice, at 40 %.
    fn choice(shutdown: ShutdownWhen) -> Config {
        Config {
            shutdown,
            shutdown_charge: 40,
            interval: 300,
            ..Config::default()
        }
    }

    /// Whether a step is a notice with that text in it.
    fn announces(step: &Step, text: &str) -> bool {
        matches!(step, Step::Announce(notice) if notice.contains(text))
    }

    #[test]
    fn the_computer_turns_off_at_the_charge_chosen_and_only_on_battery() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        // Charging again after a blackout, the charge is low and the power is there.
        assert_eq!(keeper.observe(&data("OL CHRG LB", 10), &cfg, 0), Step::Idle);
        assert_eq!(keeper.pause(&cfg), 10);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 41), &cfg, 10), Step::Idle);
        assert_eq!(keeper.pause(&cfg), 2);
        let notice = keeper.observe(&data("OB DISCHRG", 40), &cfg, 20);
        assert!(
            announces(&notice, "Battery at 40 %") && announces(&notice, "30 seconds"),
            "{notice:?}"
        );
        assert!(keeper.counting());
        assert_eq!(keeper.pause(&cfg), 1);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 49), Step::Idle);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 50), Step::Now);
        // The computer is still on: the shutdown is tried again, not at every reading.
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 51), Step::Idle);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 65), Step::Now);
    }

    #[test]
    fn the_power_back_calls_the_shutdown_off() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 0), "30 %"));
        assert_eq!(keeper.observe(&data("OL CHRG", 30), &cfg, 5), Step::CalledOff);
        assert_eq!(keeper.observe(&data("OL CHRG", 30), &cfg, 60), Step::Idle);
        // So does a change of the settings.
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 70), "30 %"));
        assert_eq!(
            keeper.observe(&data("OB", 30), &choice(ShutdownWhen::Never), 75),
            Step::CalledOff
        );
        assert_eq!(keeper.observe(&data("OB", 1), &choice(ShutdownWhen::Never), 200), Step::Idle);
        assert_eq!(keeper.pause(&choice(ShutdownWhen::Never)), 300);
    }

    #[test]
    fn a_shutdown_stopped_comes_back_only_for_a_more_pressing_reason() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        assert!(!keeper.stop());
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert!(keeper.stop());
        assert_eq!(keeper.observe(&data("OB", 20), &cfg, 60), Step::Idle);
        let low = keeper.observe(&data("OB LB", 10), &cfg, 70);
        assert!(announces(&low, "almost empty") && announces(&low, "10 seconds"), "{low:?}");
        assert!(keeper.stop());
        assert_eq!(keeper.observe(&data("OB LB", 9), &cfg, 100), Step::Idle);
        assert!(announces(&keeper.observe(&data("FSD OB LB", 9), &cfg, 110), "NUT"));
        // In the next blackout nothing is stopped any more.
        assert_eq!(keeper.observe(&data("OL", 100), &cfg, 112), Step::CalledOff);
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 200), "30 %"));
    }

    #[test]
    fn a_more_pressing_reason_shortens_the_countdown_and_never_lengthens_it() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert!(announces(&keeper.observe(&data("OB LB", 30), &cfg, 4), "10 seconds"));
        assert_eq!(keeper.observe(&data("OB LB", 30), &cfg, 14), Step::Now);
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert!(announces(&keeper.observe(&data("OB LB", 30), &cfg, 27), "3 seconds"));
    }

    #[test]
    fn the_order_of_nut_counts_only_on_battery() {
        let cfg = choice(ShutdownWhen::Fsd);
        let mut keeper = Keeper::default();
        // Left from a blackout gone by: upsd was not started again since.
        assert_eq!(keeper.observe(&data("FSD OL", 100), &cfg, 0), Step::Idle);
        assert_eq!(keeper.observe(&data("FSD OL", 100), &cfg, 10), Step::Idle);
        assert_eq!(keeper.observe(&data("OL", 100), &cfg, 20), Step::Idle);
        // The charge and an almost empty battery are for NUT to judge.
        assert_eq!(keeper.observe(&data("OB", 5), &cfg, 30), Step::Idle);
        assert_eq!(keeper.observe(&data("OB LB", 2), &cfg, 32), Step::Idle);
        let order = keeper.observe(&data("FSD OB LB", 2), &cfg, 34);
        assert!(announces(&order, "NUT") && announces(&order, "5 seconds"), "{order:?}");
        assert_eq!(keeper.observe(&data("FSD OB LB", 2), &cfg, 39), Step::Now);

        // The power back calls it off, the order still standing.
        let mut keeper = Keeper::default();
        keeper.observe(&data("FSD OB LB", 2), &cfg, 0);
        assert_eq!(keeper.observe(&data("FSD OL CHRG LB", 2), &cfg, 2), Step::CalledOff);
        assert_eq!(keeper.observe(&data("FSD OL CHRG LB", 2), &cfg, 60), Step::Idle);

        // An order given with the power on turns nothing off.
        let mut keeper = Keeper::default();
        keeper.observe(&data("OL", 100), &cfg, 0);
        assert_eq!(keeper.observe(&data("FSD OL", 100), &cfg, 5), Step::Idle);
    }

    #[test]
    fn a_server_gone_with_its_battery_almost_empty_is_an_order() {
        let cfg = choice(ShutdownWhen::Fsd);
        let gone = Err("no answer".to_string());
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB LB", 5), &cfg, 0);
        assert_eq!(keeper.observe(&gone, &cfg, 5), Step::Idle);
        assert!(announces(&keeper.observe(&gone, &cfg, 20), "almost empty"));
        assert_eq!(keeper.observe(&gone, &cfg, 30), Step::Now);
        // With the battery well up, a server that is gone says nothing of the power.
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 80), &cfg, 0);
        assert_eq!(keeper.observe(&gone, &cfg, 600), Step::Idle);
        // A countdown goes on without the server.
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert_eq!(keeper.observe(&gone, &cfg, 10), Step::Idle);
        assert_eq!(keeper.observe(&gone, &cfg, 30), Step::Now);
    }

    #[test]
    fn a_calibration_is_no_blackout() {
        let mut keeper = Keeper::default();
        assert_eq!(
            keeper.observe(&data("OB CAL LB", 5), &choice(ShutdownWhen::Charge), 0),
            Step::Idle
        );
    }

    #[test]
    fn what_would_keep_the_computer_on_is_said() {
        let full = data("OL", 100).unwrap();
        let ready = Readiness {
            upsmon: false,
            icon: true,
            autostart: true,
            allowed: Some(true),
        };
        let charge = choice(ShutdownWhen::Charge);
        assert_eq!(ready.text(&charge), "At 40 % of charge");
        assert_eq!(ready.warning(&charge, &full), "");
        assert!(ready.warning(&charge, &UpsData::default()).contains("gives no charge"));
        let no_icon = Readiness { icon: false, ..ready };
        assert_eq!(no_icon.text(&charge), "Not active");
        assert!(no_icon.warning(&charge, &full).contains("icon"));
        let this_time_only = Readiness {
            autostart: false,
            ..ready
        };
        assert!(this_time_only.warning(&charge, &full).contains("next login"));
        let refused = Readiness {
            allowed: Some(false),
            ..ready
        };
        assert!(refused.warning(&charge, &full).contains("password"));

        // With NUT here and no upsmon, no one gives the order; a server may have its own.
        let fsd = choice(ShutdownWhen::Fsd);
        assert!(ready.warning(&fsd, &full).contains("upsmon"));
        let client = Config {
            host: "nas.lan".into(),
            ..fsd
        };
        assert_eq!(ready.warning(&client, &full), "");
        assert_eq!(ready.text(&client), "When NUT orders it");

        // upsmon does it whatever the settings of ups-gui.
        let upsmon = Readiness {
            upsmon: true,
            ..Readiness::default()
        };
        assert_eq!(upsmon.text(&Config::default()), "Active");
        assert_eq!(upsmon.warning(&charge, &full), "");
    }
}
