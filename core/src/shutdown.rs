//! When this computer turns itself off in a blackout: at a charge of the battery, at a runtime
//! left, after a time on battery, or when NUT orders it (FSD). Never with the UPS on mains power,
//! whatever else it says. What is decided here the tray icon does, after a countdown the user can
//! stop.

use std::process::Command;

use crate::config::{self, Config, ShutdownAction, ShutdownWhen};
use crate::i18n::{t, tf};
use crate::nut::{self, UpsData};
use crate::usb;

/// Seconds of a server gone silent, its battery almost empty at the last reading, after which the
/// order is taken as given: the server went off before its word came through.
const SILENCE: u64 = 15;

/// Seconds before a shutdown that failed is tried again: more than a hibernation takes to begin.
const RETRY: u64 = 30;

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
    /// The limit chosen in the settings is reached: the charge, the runtime or the time on battery.
    Chosen,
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
            Self::Chosen => 30,
            Self::Low => 10,
            Self::Ordered => 5,
        }
    }

    /// Why, in words, with those settings: the limit reached is the one they choose.
    fn text(self, cfg: &Config) -> String {
        match (self, cfg.shutdown) {
            (Self::Chosen, ShutdownWhen::Runtime) => tf(
                "shutdown.at_runtime",
                &[&nut::duration_text(u64::from(cfg.shutdown_runtime) * 60)],
            ),
            (Self::Chosen, ShutdownWhen::Time) => {
                tf("shutdown.at_time", &[&nut::duration_text(u64::from(cfg.shutdown_time) * 60)])
            }
            (Self::Chosen, _) => tf("shutdown.at_charge", &[&cfg.shutdown_charge]),
            (Self::Low, _) => t("shutdown.at_low").to_string(),
            (Self::Ordered, _) => t("shutdown.at_order").to_string(),
        }
    }

    /// The notice of the shutdown, that many seconds before it.
    fn notice(self, cfg: &Config, seconds: u64) -> String {
        format!("{} {}", self.text(cfg), countdown_text(cfg.shutdown_action, seconds))
    }
}

/// What is about to happen, and in how many seconds.
pub fn countdown_text(action: ShutdownAction, seconds: u64) -> String {
    match action {
        ShutdownAction::PowerOff => tf("shutdown.off_in", &[&seconds]),
        ShutdownAction::Hibernate => tf("shutdown.hibernates_in", &[&seconds]),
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
    Now {
        /// Whether it was to turn off before, and is still on.
        again: bool,
    },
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
    /// Whether the time was up already, in this countdown.
    tried: bool,
    /// When the UPS was first seen on battery, in the blackout of the last good reading.
    on_battery: Option<u64>,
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
            self.tried = false;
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
                return Step::Now {
                    again: std::mem::replace(&mut self.tried, true),
                };
            }
            Some((_, before)) => before.min(end),
            None => end,
        };
        self.countdown = Some((reason, end));
        Step::Announce(reason.notice(cfg, end.saturating_sub(now)))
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
        let on_battery = data.has_flag("OB");
        self.on_battery = on_battery.then(|| self.on_battery.unwrap_or(now));
        // While it calibrates itself a UPS runs on its battery on purpose, with the power there.
        let blackout = on_battery && !data.has_flag("CAL");
        self.almost_empty = blackout && data.has_flag("LB");
        // Only on battery: upsd keeps the order until it is started again, and one left there by a
        // blackout gone by would turn the computer off at every start.
        if on_battery && data.has_flag("FSD") {
            return Some(Reason::Ordered);
        }
        if !blackout || cfg.shutdown == ShutdownWhen::Fsd {
            return None;
        }
        if self.almost_empty {
            return Some(Reason::Low);
        }
        let reached = match cfg.shutdown {
            ShutdownWhen::Charge => data
                .number("battery.charge")
                .is_some_and(|charge| charge <= f64::from(cfg.shutdown_charge)),
            ShutdownWhen::Runtime => data
                .runtime_secs()
                .is_some_and(|secs| secs <= u64::from(cfg.shutdown_runtime) * 60),
            ShutdownWhen::Time => self
                .on_battery
                .is_some_and(|since| now.saturating_sub(since) >= u64::from(cfg.shutdown_time) * 60),
            ShutdownWhen::Never | ShutdownWhen::Fsd => false,
        };
        reached.then_some(Reason::Chosen)
    }

    /// Stops the countdown, as the user asked. The answer is what to say of it, with what may still
    /// turn the computer off; None when there was none.
    pub fn stop(&mut self) -> Option<&'static str> {
        let (reason, _) = self.countdown.take()?;
        self.tried = false;
        self.stopped = self.stopped.max(Some(reason));
        Some(t(match reason {
            Reason::Chosen => "shutdown.stopped",
            Reason::Low => "shutdown.stopped_low",
            Reason::Ordered => "shutdown.stopped_order",
        }))
    }

    /// Starts again after a sleep of the computer, its hibernation or any other: a countdown runs
    /// again whole, for who turned the computer on to read its notice. The answer is what to say of
    /// the one that was under way, unless the next reading starts another; None when there was none.
    pub fn wake(&mut self) -> Option<&'static str> {
        let before = std::mem::take(self);
        before.countdown?;
        Some(t(if before.tried {
            "shutdown.woke"
        } else {
            "shutdown.called_off"
        }))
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
        } else if self.on_battery.is_some() {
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
    /// Whether the system lets this session turn the computer off.
    pub allowed: Allowed,
}

// ---------------------------
//   NutLimit
// ---------------------------
/// When upsmon, the part of NUT that does it, shuts this computer down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NutLimit {
    /// When the UPS says the battery is almost empty.
    Low,
    /// At a charge of the battery, in percent.
    Charge(u8),
    /// At a runtime left, in seconds.
    Runtime(u64),
}

// ---------------------------
//   NutLimit impl
// ---------------------------
impl NutLimit {
    /// The limit the driver of a UPS was given, which is when upsmon acts.
    pub fn of(data: &UpsData) -> Self {
        let limit = |name: &str| data.number(&format!("driver.parameter.override.battery.{name}.low"));
        match (limit("charge"), limit("runtime")) {
            (Some(percent), _) => Self::Charge(percent.round().clamp(0.0, 100.0) as u8),
            (_, Some(secs)) => Self::Runtime(secs.max(0.0) as u64),
            _ => Self::Low,
        }
    }

    /// The charge, when that is what it goes by.
    pub fn charge(self) -> Option<u8> {
        match self {
            Self::Charge(percent) => Some(percent),
            Self::Low | Self::Runtime(_) => None,
        }
    }

    /// When it is, as it goes on from "NUT does it".
    fn words(self) -> String {
        match self {
            Self::Low => t("settings.nut_low").to_string(),
            Self::Charge(percent) => tf("settings.nut_charge", &[&percent]),
            Self::Runtime(secs) => tf("settings.nut_runtime", &[&nut::duration_text(secs)]),
        }
    }
}

/// Whether upsmon shuts down this computer, the one the UPS of those settings is plugged into: with what
/// the last reading said of its watch.
pub fn by_nut(cfg: &Config, watched: Option<bool>) -> bool {
    cfg.is_local() && nut::upsmon_running() && watched != Some(false)
}

/// Whether the guided setup can ask again when to shut this computer down: its UPS is here, by USB.
pub fn can_ask(cfg: &Config) -> bool {
    cfg.is_local() && !usb::connected().is_empty()
}

/// That NUT does the shutdown, for the place of "Never" in the settings; the limit is None until
/// a reading tells it.
pub fn nut_does_it(limit: Option<NutLimit>) -> String {
    limit.map_or_else(
        || t("settings.shutdown_nut").to_string(),
        |limit| tf("settings.shutdown_nut_at", &[&limit.words()]),
    )
}

/// The same beside a shutdown ups-gui does: both are at work.
pub fn nut_does_it_too(limit: Option<NutLimit>) -> String {
    tf("settings.shutdown_nut_too", &[&nut_does_it(limit)])
}

// ---------------------------
//   Allowed
// ---------------------------
/// What the system lets this session do with no password; None when it does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    /// Whether it lets it shut the computer down.
    pub power_off: Option<bool>,
    /// Whether it lets it hibernate the computer, and the computer can.
    pub hibernate: Option<bool>,
}

// ---------------------------
//   Allowed impl
// ---------------------------
impl Allowed {
    /// Asks logind what those settings may need; nothing when they need nothing.
    pub fn ask(cfg: &Config) -> Self {
        if cfg.shutdown == ShutdownWhen::Never {
            return Self::default();
        }
        Self {
            power_off: can("CanPowerOff"),
            hibernate: (cfg.shutdown_action == ShutdownAction::Hibernate)
                .then(|| can("CanHibernate"))
                .flatten(),
        }
    }
}

// ---------------------------
//   Readiness impl
// ---------------------------
impl Readiness {
    /// How this computer is now; whether it is allowed is asked apart, by `Allowed::ask`.
    pub fn now(allowed: Allowed) -> Self {
        Self {
            upsmon: nut::upsmon_running(),
            icon: config::lock_held(config::TRAY_LOCK),
            autostart: config::autostart_enabled(),
            allowed,
        }
    }

    /// Whether upsmon is at work for that UPS. One that is not logged in to it hears nothing of it.
    pub fn watches(self, data: &UpsData) -> bool {
        self.upsmon && data.watched != Some(false)
    }

    /// Whether this computer turns off by itself, and when, in a few words.
    pub fn text(self, cfg: &Config, data: &UpsData) -> String {
        let upsmon = self.watches(data);
        match cfg.shutdown {
            // upsmon at the word of the UPS, and ups-gui as its net: the first that comes.
            ShutdownWhen::Charge if self.icon && upsmon && cfg.is_local() && NutLimit::of(data) == NutLimit::Low => {
                tf("shutdown.on_low_or_charge", &[&cfg.shutdown_charge])
            }
            ShutdownWhen::Charge if self.icon => tf("shutdown.on_charge", &[&cfg.shutdown_charge]),
            ShutdownWhen::Runtime if self.icon => tf(
                "shutdown.on_runtime",
                &[&nut::duration_text(u64::from(cfg.shutdown_runtime) * 60)],
            ),
            ShutdownWhen::Time if self.icon => {
                tf("shutdown.on_time", &[&nut::duration_text(u64::from(cfg.shutdown_time) * 60)])
            }
            ShutdownWhen::Fsd if self.icon => t("shutdown.on_fsd").to_string(),
            _ if upsmon => match NutLimit::of(data) {
                NutLimit::Charge(percent) => tf("shutdown.on_charge", &[&percent]),
                NutLimit::Runtime(secs) => tf("shutdown.on_runtime", &[&nut::duration_text(secs)]),
                NutLimit::Low => t("shutdown.on_low").to_string(),
            },
            _ => t("shutdown.off").to_string(),
        }
    }

    /// What would keep this computer from turning off in time; empty when nothing would.
    pub fn warning(self, cfg: &Config, data: &UpsData) -> String {
        let key = match cfg.shutdown {
            // upsmon does it, whatever is of ups-gui.
            _ if self.watches(data) => return String::new(),
            ShutdownWhen::Never if self.upsmon => "shutdown.not_watched",
            ShutdownWhen::Never => "shutdown.warning",
            _ if !self.icon => "shutdown.no_icon",
            _ if self.allowed.power_off == Some(false) => "shutdown.not_allowed",
            // The order is given by the upsmon of the computer upsd runs on.
            ShutdownWhen::Fsd if self.upsmon && cfg.is_local() => "shutdown.not_watched",
            ShutdownWhen::Fsd if cfg.is_local() => "shutdown.no_order",
            ShutdownWhen::Charge if data.number("battery.charge").is_none() => "shutdown.no_charge",
            ShutdownWhen::Runtime if data.runtime_secs().is_none() => "shutdown.no_runtime",
            _ if self.allowed.hibernate == Some(false) => "shutdown.no_hibernation",
            _ if !self.autostart => "shutdown.no_autostart",
            _ => return String::new(),
        };
        t(key).to_string()
    }
}

// ---------------------------
//   can
// ---------------------------
/// The answer of logind to one of its questions, CanPowerOff or CanHibernate; None when it cannot
/// be asked. busctl comes with logind, and spares the windows a D-Bus library.
fn can(question: &str) -> Option<bool> {
    let output = Command::new("busctl")
        .args(["--system", "call", "org.freedesktop.login1", "/org/freedesktop/login1"])
        .args(["org.freedesktop.login1.Manager", question])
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
            announces(&notice, "Battery down to 40 %") && announces(&notice, "30 seconds"),
            "{notice:?}"
        );
        assert!(keeper.counting());
        assert_eq!(keeper.pause(&cfg), 1);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 49), Step::Idle);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 50), Step::Now { again: false });
        // The computer is still on: the shutdown is tried again, not at every reading.
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 79), Step::Idle);
        assert_eq!(keeper.observe(&data("OB DISCHRG", 39), &cfg, 80), Step::Now { again: true });
    }

    #[test]
    fn the_power_back_calls_the_shutdown_off() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 0), "40 %"));
        assert_eq!(keeper.observe(&data("OL CHRG", 30), &cfg, 5), Step::CalledOff);
        assert_eq!(keeper.observe(&data("OL CHRG", 30), &cfg, 60), Step::Idle);
        // So does a change of the settings.
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 70), "40 %"));
        assert_eq!(
            keeper.observe(&data("OB", 30), &choice(ShutdownWhen::Never), 75),
            Step::CalledOff
        );
        assert_eq!(keeper.observe(&data("OB", 1), &choice(ShutdownWhen::Never), 200), Step::Idle);
        assert_eq!(keeper.pause(&choice(ShutdownWhen::Never)), 300);
    }

    #[test]
    fn a_hibernation_that_took_place_is_not_one_called_off() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        assert_eq!(keeper.wake(), None);
        // Put to sleep by other hands during the countdown.
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert_eq!(keeper.wake(), Some(t("shutdown.called_off")));
        // Hibernated at its end, and turned on again with the power still out: it counts again whole.
        assert!(matches!(keeper.observe(&data("OB", 30), &cfg, 10), Step::Announce(_)));
        assert_eq!(keeper.observe(&data("OB", 30), &cfg, 40), Step::Now { again: false });
        assert_eq!(keeper.wake(), Some(t("shutdown.woke")));
        let step = keeper.observe(&data("OB", 30), &cfg, 41);
        assert!(announces(&step, "30 seconds"), "{step:?}");
        assert_eq!(keeper.observe(&data("OB", 30), &cfg, 71), Step::Now { again: false });
        // Turned on again with the power back.
        assert_eq!(keeper.wake(), Some(t("shutdown.woke")));
        assert_eq!(keeper.observe(&data("OL", 30), &cfg, 72), Step::Idle);
    }

    #[test]
    fn a_shutdown_stopped_comes_back_only_for_a_more_pressing_reason() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        assert_eq!(keeper.stop(), None);
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert_eq!(keeper.stop(), Some(t("shutdown.stopped")));
        assert_eq!(keeper.observe(&data("OB", 20), &cfg, 60), Step::Idle);
        let low = keeper.observe(&data("OB LB", 10), &cfg, 70);
        assert!(announces(&low, "almost empty") && announces(&low, "10 seconds"), "{low:?}");
        // What is said of it is not that it may come back for what it was just stopped for.
        assert_eq!(keeper.stop(), Some(t("shutdown.stopped_low")));
        assert_eq!(keeper.observe(&data("OB LB", 9), &cfg, 100), Step::Idle);
        assert!(announces(&keeper.observe(&data("FSD OB LB", 9), &cfg, 110), "NUT"));
        assert_eq!(keeper.stop(), Some(t("shutdown.stopped_order")));
        assert_eq!(keeper.observe(&data("FSD OB LB", 8), &cfg, 120), Step::Idle);
        // In the next blackout nothing is stopped any more.
        assert_eq!(keeper.observe(&data("OL", 100), &cfg, 130), Step::Idle);
        assert!(announces(&keeper.observe(&data("OB", 30), &cfg, 200), "40 %"));
    }

    #[test]
    fn a_more_pressing_reason_shortens_the_countdown_and_never_lengthens_it() {
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert!(announces(&keeper.observe(&data("OB LB", 30), &cfg, 4), "10 seconds"));
        assert_eq!(keeper.observe(&data("OB LB", 30), &cfg, 14), Step::Now { again: false });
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
        assert_eq!(keeper.observe(&data("FSD OB LB", 2), &cfg, 39), Step::Now { again: false });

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
        assert_eq!(keeper.observe(&gone, &cfg, 30), Step::Now { again: false });
        // With the battery well up, a server that is gone says nothing of the power.
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 80), &cfg, 0);
        assert_eq!(keeper.observe(&gone, &cfg, 600), Step::Idle);
        // A countdown goes on without the server.
        let cfg = choice(ShutdownWhen::Charge);
        let mut keeper = Keeper::default();
        keeper.observe(&data("OB", 30), &cfg, 0);
        assert_eq!(keeper.observe(&gone, &cfg, 10), Step::Idle);
        assert_eq!(keeper.observe(&gone, &cfg, 30), Step::Now { again: false });
    }

    #[test]
    fn the_computer_turns_off_at_the_runtime_left_chosen() {
        let cfg = choice(ShutdownWhen::Runtime);
        let left = |secs: u32| {
            data("OB", 80).map(|mut d| {
                d.vars.insert("battery.runtime".into(), secs.to_string());
                d
            })
        };
        let mut keeper = Keeper::default();
        assert_eq!(keeper.observe(&data("OB", 10), &cfg, 0), Step::Idle);
        assert_eq!(keeper.observe(&left(301), &cfg, 2), Step::Idle);
        assert!(announces(&keeper.observe(&left(300), &cfg, 4), "has 5 min left or less"));
        // The runtime left grows when the load falls: the limit is no longer reached.
        assert_eq!(keeper.observe(&left(500), &cfg, 6), Step::CalledOff);
    }

    #[test]
    fn the_computer_turns_off_after_the_time_on_battery_chosen() {
        let cfg = choice(ShutdownWhen::Time);
        let mut keeper = Keeper::default();
        assert_eq!(keeper.observe(&data("OB", 90), &cfg, 100), Step::Idle);
        assert_eq!(keeper.observe(&data("OB", 80), &cfg, 699), Step::Idle);
        assert!(announces(
            &keeper.observe(&data("OB", 80), &cfg, 700),
            "On battery for 10 min"
        ));
        // The next blackout counts from its own start; a battery almost empty does not wait.
        assert_eq!(keeper.observe(&data("OL", 80), &cfg, 702), Step::CalledOff);
        assert_eq!(keeper.observe(&data("OB", 80), &cfg, 900), Step::Idle);
        assert!(announces(&keeper.observe(&data("OB LB", 8), &cfg, 910), "almost empty"));
        // With the server silent no one knows whether the power is back: the time alone decides nothing.
        let mut keeper = Keeper::default();
        assert_eq!(keeper.observe(&data("OB", 90), &cfg, 0), Step::Idle);
        assert_eq!(keeper.observe(&Err("no answer".into()), &cfg, 5000), Step::Idle);
    }

    #[test]
    fn the_notice_says_what_is_about_to_happen() {
        let cfg = Config {
            shutdown_action: ShutdownAction::Hibernate,
            ..choice(ShutdownWhen::Charge)
        };
        let mut keeper = Keeper::default();
        assert!(announces(
            &keeper.observe(&data("OB", 30), &cfg, 0),
            "hibernates in 30 seconds"
        ));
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
            allowed: Allowed {
                power_off: Some(true),
                hibernate: None,
            },
        };
        let charge = choice(ShutdownWhen::Charge);
        assert_eq!(ready.text(&charge, &UpsData::default()), "At 40 % of charge");
        assert_eq!(ready.warning(&charge, &full), "");
        assert!(ready.warning(&charge, &UpsData::default()).contains("gives no charge"));
        let no_icon = Readiness { icon: false, ..ready };
        assert_eq!(no_icon.text(&charge, &UpsData::default()), "Not active");
        assert!(no_icon.warning(&charge, &full).contains("icon"));
        let this_time_only = Readiness {
            autostart: false,
            ..ready
        };
        assert!(this_time_only.warning(&charge, &full).contains("next login"));
        let refused = Readiness {
            allowed: Allowed {
                power_off: Some(false),
                hibernate: None,
            },
            ..ready
        };
        assert!(refused.warning(&charge, &full).contains("password"));

        // A computer that cannot hibernate shuts down, and that is said.
        let no_swap = Readiness {
            allowed: Allowed {
                power_off: Some(true),
                hibernate: Some(false),
            },
            ..ready
        };
        assert!(no_swap.warning(&charge, &full).contains("cannot hibernate"));
        let runtime = choice(ShutdownWhen::Runtime);
        assert!(ready.warning(&runtime, &full).contains("gives no runtime"));
        assert_eq!(ready.text(&runtime, &UpsData::default()), "At 5 min of runtime left");
        assert_eq!(
            ready.text(&choice(ShutdownWhen::Time), &UpsData::default()),
            "After 10 min on battery"
        );

        // With NUT here and no upsmon, no one gives the order; a server may have its own.
        let fsd = choice(ShutdownWhen::Fsd);
        assert!(ready.warning(&fsd, &full).contains("upsmon"));
        let client = Config {
            host: "nas.lan".into(),
            ..fsd
        };
        assert_eq!(ready.warning(&client, &full), "");
        assert_eq!(ready.text(&client, &UpsData::default()), "When NUT orders it");

        // upsmon does it whatever the settings of ups-gui.
        let upsmon = Readiness {
            upsmon: true,
            ..Readiness::default()
        };
        let mut given = UpsData::default();
        let both = Readiness { upsmon: true, ..ready };
        assert_eq!(both.text(&charge, &given), "When the battery is almost empty, or at 40 %");
        assert_eq!(upsmon.text(&Config::default(), &given), "When the battery is almost empty");
        given
            .vars
            .insert("driver.parameter.override.battery.charge.low".into(), "50".into());
        assert_eq!(upsmon.text(&Config::default(), &given), "At 50 % of charge");
        assert_eq!(upsmon.warning(&charge, &full), "");
        assert_eq!(both.text(&charge, &given), "At 40 % of charge");
    }

    #[test]
    fn an_upsmon_that_does_not_watch_the_ups_protects_nothing() {
        let upsmon = Readiness {
            upsmon: true,
            ..Readiness::default()
        };
        let of = |watched: Option<bool>| UpsData {
            watched,
            ..data("OL", 100).unwrap()
        };
        let never = Config::default();
        // An old upsd does not tell: one that runs is taken for at work.
        for watched in [Some(true), None] {
            assert_eq!(upsmon.warning(&never, &of(watched)), "");
            assert_eq!(upsmon.text(&never, &of(watched)), "When the battery is almost empty");
        }
        // Its password is wrong, or it watches the UPS of a NAS.
        assert!(upsmon.warning(&never, &of(Some(false))).contains("does not watch this UPS"));
        assert_eq!(upsmon.text(&never, &of(Some(false))), "Not active");
        assert!(!by_nut(&never, Some(false)));
        // ups-gui at its icon does it all the same, but for the order of NUT, which would never come.
        let icon = Readiness {
            icon: true,
            autostart: true,
            ..upsmon
        };
        assert_eq!(icon.warning(&choice(ShutdownWhen::Charge), &of(Some(false))), "");
        assert!(icon
            .warning(&choice(ShutdownWhen::Fsd), &of(Some(false)))
            .contains("does not watch this UPS"));
    }

    #[test]
    fn the_settings_say_that_nut_does_it_and_when() {
        let given = |name: &str, value: &str| {
            let mut data = UpsData::default();
            data.vars
                .insert(format!("driver.parameter.override.battery.{name}.low"), value.into());
            NutLimit::of(&data)
        };
        assert_eq!(NutLimit::of(&UpsData::default()), NutLimit::Low);
        assert_eq!(given("charge", "20").charge(), Some(20));
        assert_eq!(given("runtime", "300").charge(), None);
        assert_eq!(nut_does_it(Some(given("charge", "20"))), "NUT does it at 20 %");
        assert_eq!(nut_does_it(Some(given("runtime", "300"))), "NUT does it with 5 min left");
        assert_eq!(
            nut_does_it(Some(NutLimit::Low)),
            "NUT does it when the battery is almost empty"
        );
        assert_eq!(nut_does_it(None), "NUT does it");
        assert!(nut_does_it_too(Some(NutLimit::Charge(20))).starts_with("NUT does it at 20 % too"));
    }
}
