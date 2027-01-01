//! How the battery holds, told from the blackouts seen: the same load asked of it, does it give
//! what it gave? It compares the battery with itself, so it needs no data sheet.
//!
//! Where the UPS measures the charge, what is compared is how much came out of each percent of it.
//! Where the charge is only a guess of the driver, a made-up number would be compared with
//! another: there it is the voltage of the battery after a minute of blackout, which sinks
//! further under the same load as a battery ages.

use crate::history::{Blackout, State};
use crate::i18n::{t, tf};

/// How many blackouts alike it takes: two for what the battery gave, two for what it gives.
const NEEDED: usize = 4;

/// How far apart, in points of percentage, the loads of two blackouts alike may be.
const SAME_LOAD: f64 = 10.0;

/// The shortest blackout, in seconds, and the smallest fall of the charge, in percent, that tell
/// something of a charge measured in whole points.
const MEASURABLE: (u64, u8) = (120, 10);

/// The lowest charge a blackout may start from for its voltage to be compared.
const FULL: u8 = 90;

/// How long, in seconds, the battery must have rested from the blackout before, for its voltage
/// to be compared: the time of a full charge, with some to spare.
const REST: u64 = 12 * 3600;

/// Below these shares of what it gave the battery is weaker, and worn: by the charge and by the
/// voltage, which moves far less. A battery is taken as at its end at 80 % of its capacity by the
/// makers; a blackout is no laboratory, and five points more are left to chance.
const BY_CHARGE: (f64, f64) = (0.75, 0.55);
/// See `BY_CHARGE`.
const BY_VOLTAGE: (f64, f64) = (0.96, 0.92);

// ---------------------------
//   Health
// ---------------------------
/// What the blackouts tell of the battery, from the best.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Health {
    /// Not enough blackouts alike yet.
    #[default]
    Unknown,
    /// It gives what it gave.
    Good,
    /// It gives less: the share, in percent, and whether it is of the charge or of the voltage.
    Weaker(Share),
    /// It gives much less: time to replace it.
    Worn(Share),
}

// ---------------------------
//   Share
// ---------------------------
/// What the battery gives of what it gave, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Share {
    /// Of the time it lasts, by the charge the UPS measures.
    Time(u8),
    /// Of the voltage it holds under load.
    Voltage(u8),
}

// ---------------------------
//   Health impl
// ---------------------------
impl Health {
    /// What the blackouts, oldest first, tell of the battery.
    pub fn of(blackouts: &[Blackout]) -> Self {
        // The charge first: it says how long the battery lasts, which is what matters.
        [
            judge(&alike(blackouts, by_charge), BY_CHARGE, Share::Time),
            judge(&alike(blackouts, by_voltage), BY_VOLTAGE, Share::Voltage),
        ]
        .into_iter()
        .find(|health| *health != Self::Unknown)
        .unwrap_or_default()
    }

    /// How bad it is, whatever the share: what a notification goes by.
    fn rank(self) -> u8 {
        match self {
            Self::Unknown | Self::Good => 0,
            Self::Weaker(_) => 1,
            Self::Worn(_) => 2,
        }
    }

    /// Whether it is worse than another, enough to say it.
    pub fn is_worse_than(self, before: Self) -> bool {
        self.rank() > before.rank()
    }

    /// Whether the battery is at its end.
    pub fn is_worn(self) -> bool {
        matches!(self, Self::Worn(_))
    }

    /// The same in words, for the history.
    pub fn text(self) -> String {
        match self {
            Self::Unknown => tf("health.unknown", &[&NEEDED]),
            Self::Good => t("health.good").to_string(),
            Self::Weaker(share) => format!("{} {}", share.text(), t("health.weaker")),
            Self::Worn(share) => format!("{} {}", share.text(), t("health.worn")),
        }
    }
}

// ---------------------------
//   Share impl
// ---------------------------
impl Share {
    /// The share in words.
    fn text(self) -> String {
        match self {
            Self::Time(percent) => tf("health.time", &[&percent]),
            Self::Voltage(percent) => tf("health.voltage", &[&percent]),
        }
    }
}

// ---------------------------
//   The measures
// ---------------------------
/// A measure of a blackout, given the one before it; None when that blackout does not tell.
type Gauge = fn(&Blackout, Option<&Blackout>) -> Option<f64>;

/// What came out of each percent of the charge: the time by the load. Only where the UPS measures
/// the charge.
fn by_charge(blackout: &Blackout, _before: Option<&Blackout>) -> Option<f64> {
    let lasted = blackout.end.saturating_sub(blackout.start);
    let fall = blackout.first?.checked_sub(blackout.lowest?)?;
    (blackout.measured && lasted >= MEASURABLE.0 && fall >= MEASURABLE.1)
        .then_some(lasted as f64 * blackout.load? / f64::from(fall))
}

/// The voltage after a minute, of a battery that was full and rested.
fn by_voltage(blackout: &Blackout, before: Option<&Blackout>) -> Option<f64> {
    let rested = before.is_none_or(|before| blackout.start.saturating_sub(before.end) >= REST);
    // A guessed charge falls with the voltage as the blackout begins: it says nothing of it.
    let full = !blackout.measured || blackout.first.is_none_or(|charge| charge >= FULL);
    blackout.voltage.filter(|volts| rested && full && *volts > 0.0)
}

/// The measures of the blackouts like the last one that has any: the same UPS, about the same load.
fn alike(blackouts: &[Blackout], gauge: Gauge) -> Vec<f64> {
    let measured: Vec<(&Blackout, f64, f64)> = blackouts
        .iter()
        .enumerate()
        .filter(|(_, blackout)| blackout.state != State::Open)
        .filter_map(|(at, blackout)| {
            let before = at.checked_sub(1).and_then(|at| blackouts.get(at));
            Some((blackout, blackout.load?, gauge(blackout, before)?))
        })
        .collect();
    let Some(&(last, load, _)) = measured.last() else {
        return Vec::new();
    };
    measured
        .iter()
        .filter(|(blackout, its, _)| blackout.ups == last.ups && (its - load).abs() <= SAME_LOAD)
        .map(|(_, _, value)| *value)
        .collect()
}

// ---------------------------
//   judge
// ---------------------------
/// Compares the last two measures with the best two in a row before them. Of two the one in
/// favour of the battery counts now, and the one against it counts then: a single odd blackout
/// raises no alarm. A battery replaced sets its own best.
fn judge(measures: &[f64], limits: (f64, f64), share: fn(u8) -> Share) -> Health {
    if measures.len() < NEEDED {
        return Health::Unknown;
    }
    let (then, now) = measures.split_at(measures.len() - 2);
    let best = then.windows(2).map(|pair| pair[0].min(pair[1])).fold(0.0, f64::max);
    let ratio = now.iter().copied().fold(0.0, f64::max) / best;
    let share = share((ratio * 100.0).round().clamp(0.0, 100.0) as u8);
    if ratio < limits.1 {
        Health::Worn(share)
    } else if ratio < limits.0 {
        Health::Weaker(share)
    } else {
        Health::Good
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blackout that many days in, at a load of 30 %, its charge measured by the UPS.
    fn measured(day: u64, minutes: u64, lowest: u8) -> Blackout {
        Blackout {
            start: day * 86400,
            end: day * 86400 + minutes * 60,
            lowest: Some(lowest),
            state: State::Closed,
            first: Some(100),
            load: Some(30.0),
            voltage: None,
            measured: true,
            ups: "a".into(),
        }
    }

    /// One whose charge is a guess, with the voltage after a minute.
    fn guessed(day: u64, volts: f64) -> Blackout {
        Blackout {
            voltage: Some(volts),
            measured: false,
            ..measured(day, 5, 60)
        }
    }

    #[test]
    fn a_battery_that_lasts_less_is_weaker_then_worn() {
        // 10 minutes for 20 % of the charge, twice.
        let mut seen = vec![measured(1, 10, 80), measured(2, 10, 80), measured(3, 10, 70)];
        assert_eq!(Health::of(&seen), Health::Unknown);
        // One bad blackout is not enough.
        seen.push(measured(4, 10, 80));
        assert_eq!(Health::of(&seen), Health::Good);
        seen.extend([measured(5, 10, 71), measured(6, 10, 70)]);
        let weaker = Health::of(&seen);
        assert_eq!(weaker, Health::Weaker(Share::Time(69)));
        assert!(weaker.is_worse_than(Health::Good) && !weaker.is_worse_than(Health::Weaker(Share::Time(74))));
        assert!(weaker.text().contains("69\u{a0}%"), "{}", weaker.text());
        seen.extend([measured(7, 10, 60), measured(8, 10, 58)]);
        assert!(Health::of(&seen).is_worn());
        // A new battery: as good as the first.
        seen.extend([measured(9, 10, 80), measured(10, 10, 80)]);
        assert_eq!(Health::of(&seen), Health::Good);
    }

    #[test]
    fn a_guessed_charge_gives_way_to_the_voltage() {
        let mut seen = vec![guessed(1, 12.4), guessed(2, 12.3), guessed(3, 12.4), guessed(4, 12.3)];
        assert_eq!(Health::of(&seen), Health::Good);
        seen.extend([guessed(5, 11.7), guessed(6, 11.6)]);
        assert_eq!(Health::of(&seen), Health::Weaker(Share::Voltage(95)));
        seen.extend([guessed(7, 11.1), guessed(8, 11.0)]);
        assert!(Health::of(&seen).is_worn());
    }

    #[test]
    fn only_blackouts_alike_are_compared() {
        let good = [guessed(1, 12.4), guessed(2, 12.4)];
        let low = |change: fn(&mut Blackout)| {
            let mut later = [guessed(5, 11.0), guessed(6, 11.0)];
            later.iter_mut().for_each(change);
            Health::of(&[good.clone(), later].concat())
        };
        assert!(low(|_| {}).is_worn());
        // Another load, another UPS, a battery not full, a load not known, a blackout going on.
        assert_eq!(low(|b| b.load = Some(60.0)), Health::Unknown);
        assert_eq!(low(|b| b.ups = "b".into()), Health::Unknown);
        let half_full = |b: &mut Blackout| (b.first, b.measured) = (Some(70), true);
        assert_eq!(low(half_full), Health::Unknown);
        assert_eq!(low(|b| b.load = None), Health::Unknown);
        assert_eq!(low(|b| b.state = State::Open), Health::Unknown);
        // A battery that had no time to charge again.
        let mut soon = guessed(6, 11.0);
        soon.start = guessed(5, 11.0).end + 3600;
        assert_eq!(
            Health::of(&[good.to_vec(), vec![guessed(5, 11.0), soon]].concat()),
            Health::Unknown
        );
    }
}
