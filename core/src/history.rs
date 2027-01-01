//! The blackouts ups-gui has seen: when the power went, for how long, and how far down the
//! battery came. The tray icon, which runs all the time, records them; the windows show them.
//!
//! They are kept in a small file of the user's state folder, one line per blackout, written
//! again whole at each change: a reader never finds half of it.

use std::fmt::Write as _;
use std::fs;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config;
use crate::health::Health;
use crate::i18n::tf;
use crate::nut::{self, Level, UpsData};

/// The file of the blackouts, in the state folder of ups-gui.
const FILE: &str = "blackouts.tsv";

/// How many blackouts are kept: the oldest go.
const MAX_BLACKOUTS: usize = 200;

/// How long, in seconds, a blackout may go unseen and still be the same one, with the computer on all the
/// while. Past that what happened meanwhile is not known.
const STALE: u64 = 600;

/// When, in seconds from the start of a blackout, the voltage of the battery is noted: past the
/// first dip, and before a small battery is far down. A reading later than that is not used.
const SETTLED: RangeInclusive<u64> = 60..=180;

// ---------------------------
//   Blackout
// ---------------------------
/// One blackout. The times are seconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Blackout {
    /// When the UPS was first seen on battery.
    pub start: u64,
    /// When it was last seen on battery, or when it was seen back on mains power.
    pub end: u64,
    /// The lowest charge seen, in percent, when the UPS gives a charge.
    pub lowest: Option<u8>,
    /// How it ended, as far as ups-gui saw.
    pub state: State,
    /// The charge it started from, in percent, when the UPS gives a charge.
    pub first: Option<u8>,
    /// The mean load, in percent, when the UPS gives a load.
    pub load: Option<f64>,
    /// The voltage of the battery after a minute, when the UPS gives one.
    pub voltage: Option<f64>,
    /// Whether the UPS measured the charge; false for a guess of the driver.
    pub measured: bool,
    /// The model of the UPS; empty for a blackout an older ups-gui wrote.
    pub ups: String,
}

// ---------------------------
//   State
// ---------------------------
/// How a blackout ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It has not: the UPS is on battery.
    Open,
    /// The power came back, and ups-gui saw it.
    Closed,
    /// ups-gui lost sight of it: the computer went off, most likely, before the power came back.
    Cut,
}

// ---------------------------
//   State impl
// ---------------------------
impl State {
    /// The state as the file writes it.
    fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Cut => "cut",
        }
    }

    /// The state of a name of the file.
    fn from_name(name: &str) -> Option<Self> {
        [Self::Open, Self::Closed, Self::Cut]
            .into_iter()
            .find(|state| state.name() == name)
    }
}

// ---------------------------
//   Blackout impl
// ---------------------------
impl Blackout {
    /// One that starts with this reading, at that time.
    fn new(data: &UpsData, now: u64) -> Self {
        let charge = data.charge_percent();
        Self {
            start: now,
            end: now,
            lowest: charge,
            state: State::Open,
            first: charge,
            load: data.number("ups.load"),
            voltage: None,
            measured: charge.is_some() && !data.is_estimated("battery.charge"),
            // A name of the server must stay a field of its line.
            ups: data.model().replace(char::is_control, " "),
        }
    }

    /// Takes in a reading of the UPS still on battery.
    fn go_on(&mut self, data: &UpsData, now: u64) {
        let (before, lasted) = (self.end.saturating_sub(self.start), now.saturating_sub(self.start));
        self.end = now;
        self.lowest = match (self.lowest, data.charge_percent()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Each load counts for the time since the reading before.
        self.load = match (self.load, data.number("ups.load")) {
            (Some(mean), Some(load)) if lasted > 0 => {
                let (before, lasted) = (before as f64, lasted as f64);
                Some(mean.mul_add(before, load * (lasted - before)) / lasted)
            }
            (mean, load) => mean.or(load),
        };
        if self.voltage.is_none() && SETTLED.contains(&lasted) && !data.is_estimated("battery.voltage") {
            self.voltage = data.number("battery.voltage");
        }
    }

    /// The blackout in words, without its date: how long it lasted and how far down the
    /// battery came. "12 min · battery down to 64 %".
    pub fn text(&self) -> String {
        let lasted = nut::duration_text(self.end.saturating_sub(self.start));
        let length = match self.state {
            State::Closed => lasted,
            State::Open => tf("history.ongoing", &[&lasted]),
            State::Cut => tf("history.cut", &[&lasted]),
        };
        match self.lowest {
            Some(charge) => format!("{length} · {}", tf("history.lowest", &[&charge])),
            None => length,
        }
    }
}

// ---------------------------
//   The file
// ---------------------------
/// The file of the blackouts.
pub(crate) fn path() -> PathBuf {
    config::state_dir().join(FILE)
}

/// The blackouts of a file's text, oldest first. A line that does not read is left out.
fn parse(text: &str) -> Vec<Blackout> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let start = fields.next()?.parse().ok()?;
            let end = fields.next()?.parse().ok()?;
            let lowest = fields.next()?.parse().ok();
            let state = State::from_name(fields.next()?)?;
            // What follows came later: the lines of an older ups-gui end here.
            let mut more = || fields.next().unwrap_or_default();
            Some(Blackout {
                start,
                end,
                lowest,
                state,
                first: more().parse().ok(),
                load: more().parse().ok().filter(|load: &f64| load.is_finite()),
                voltage: more().parse().ok().filter(|volts: &f64| volts.is_finite()),
                measured: more() == MEASURED,
                ups: more().to_string(),
            })
        })
        .collect()
}

/// How the file writes that the charge was measured.
const MEASURED: &str = "measured";

/// The text of the file for these blackouts: start, end, lowest charge, state, first charge, mean
/// load, voltage after a minute, whether the charge was measured, UPS. A dash stands for none.
fn format(blackouts: &[Blackout]) -> String {
    let mut text = String::new();
    for b in blackouts {
        let none = || "-".to_string();
        let charge = |charge: Option<u8>| charge.map_or_else(none, |charge| charge.to_string());
        let number = |number: Option<f64>| number.map_or_else(none, |number| format!("{number:.2}"));
        let fields = [
            b.start.to_string(),
            b.end.to_string(),
            charge(b.lowest),
            b.state.name().to_string(),
            charge(b.first),
            number(b.load),
            number(b.voltage),
            if b.measured { MEASURED.to_string() } else { none() },
            b.ups.clone(),
        ];
        // Writing to a string cannot fail.
        let _ = writeln!(text, "{}", fields.join("\t"));
    }
    text
}

/// When this computer was started, in seconds since 1970, as /proc/stat tells it: "btime 1798713171".
fn started(stat: &str) -> Option<u64> {
    stat.lines()
        .find_map(|line| line.strip_prefix("btime "))
        .and_then(|time| time.trim().parse().ok())
}

// ---------------------------
//   Recorder
// ---------------------------
/// Records the blackouts, from one reading to the next.
pub struct Recorder {
    /// The blackouts on file, oldest first.
    blackouts: Vec<Blackout>,
    /// Whether the computer slept, or was off, since the last good reading.
    away: bool,
    /// Whether the list changed since it was last written.
    unsaved: bool,
}

// ---------------------------
//   Recorder impl
// ---------------------------
impl Recorder {
    /// A recorder that goes on from the file.
    pub fn new() -> Self {
        let blackouts = fs::read_to_string(path()).map(|text| parse(&text)).unwrap_or_default();
        let started = started(&fs::read_to_string("/proc/stat").unwrap_or_default());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        Self::on(blackouts, started.unwrap_or_default()..=now)
    }

    /// A recorder that goes on from those blackouts, on a computer that has been on for that time by its
    /// clock, which is wrong now and then until the network is there. One that went off in a blackout, and
    /// is on again within minutes, was away as one that slept.
    fn on(blackouts: Vec<Blackout>, up: RangeInclusive<u64>) -> Self {
        let away = blackouts.last().is_some_and(|last| !up.contains(&last.end));
        Self {
            blackouts,
            away,
            unsaved: false,
        }
    }

    /// The computer slept, its hibernation in a blackout included: a blackout under way ends
    /// where it was last seen. Counted as time on battery, the sleep would make the battery look
    /// better than it is, and the next blackout look worse.
    pub fn sleep(&mut self) {
        self.away = true;
    }

    /// Takes a reading, at a time in seconds since 1970. The answer is how the battery holds, when a
    /// blackout just over shows it worse than before.
    pub fn observe(&mut self, result: &Result<UpsData, String>, now: u64) -> Option<Health> {
        let over = self.over();
        self.unsaved |= self.note(result, now);
        let (before, after) = (self.health(over), self.health(self.over()));
        (self.over() != over && after.is_worse_than(before)).then_some(after)
    }

    /// Writes the file when a reading changed the history. It waits for the disk, which may have a lot to
    /// do: whatever a blackout calls for comes before. A failure is only logged: the next change tries
    /// again.
    pub fn save(&mut self) {
        if !std::mem::take(&mut self.unsaved) {
            return;
        }
        if let Err(e) = config::replace(&path(), &format(&self.blackouts)) {
            eprintln!("ups-gui: {}", tf("history.not_saved", &[&e]));
        }
    }

    /// How many blackouts are over: all, or all but the last.
    fn over(&self) -> usize {
        let open = self.blackouts.last().is_some_and(|b| b.state == State::Open);
        self.blackouts.len() - usize::from(open)
    }

    /// What the first blackouts, that many, tell of the battery.
    fn health(&self, first: usize) -> Health {
        Health::of(self.blackouts.get(..first).unwrap_or_default())
    }

    /// Takes a reading into the list; true when the list changed. A reading that failed says
    /// nothing of the power, and changes nothing.
    fn note(&mut self, result: &Result<UpsData, String>, now: u64) -> bool {
        let Ok(data) = result else { return false };
        let on_battery = matches!(data.level(), Level::OnBattery | Level::LowBattery);

        // A blackout left open and not seen for long is one ups-gui lost sight of.
        let away = std::mem::take(&mut self.away);
        let mut changed = false;
        if let Some(open) = self.blackouts.last_mut().filter(|b| b.state == State::Open) {
            if away || now.saturating_sub(open.end) > STALE {
                open.state = State::Cut;
            } else if on_battery {
                open.go_on(data, now);
            } else {
                open.end = now;
                open.state = State::Closed;
            }
            changed = true;
        }
        let open = self.blackouts.last().is_some_and(|b| b.state == State::Open);
        if on_battery && !open {
            self.blackouts.push(Blackout::new(data, now));
            let extra = self.blackouts.len().saturating_sub(MAX_BLACKOUTS);
            self.blackouts.drain(..extra);
            changed = true;
        }
        changed
    }
}

// ---------------------------
//   Default for Recorder
// ---------------------------
impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------
//   Reader
// ---------------------------
/// Reads the blackouts for a window, again only when the file changed.
#[derive(Default)]
pub struct Reader {
    /// When the file read last was written.
    modified: Option<SystemTime>,
    /// What it held, newest first: the date of each blackout and its text.
    rows: Vec<(u64, String)>,
    /// What they tell of the battery.
    health: Health,
}

// ---------------------------
//   Reader impl
// ---------------------------
impl Reader {
    /// The blackouts, newest first: when each started, in seconds since 1970, and its text.
    pub fn rows(&mut self) -> &[(u64, String)] {
        let modified = fs::metadata(path()).and_then(|meta| meta.modified()).ok();
        if modified != self.modified {
            self.modified = modified;
            let blackouts = fs::read_to_string(path()).map(|text| parse(&text)).unwrap_or_default();
            self.health = Health::of(&blackouts);
            self.rows = blackouts.iter().rev().map(|b| (b.start, b.text())).collect();
        }
        &self.rows
    }

    /// What the blackouts of the last `rows` tell of the battery.
    pub fn health(&self) -> Health {
        self.health
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A good reading with that ups.status and that charge.
    // A Result, as the recorder takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn data(status: &str, charge: &str) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), status.into());
        d.vars.insert("battery.charge".into(), charge.into());
        Ok(d)
    }

    /// A recorder with nothing on file, that writes none.
    fn recorder() -> Recorder {
        Recorder::on(Vec::new(), 0..=0)
    }

    #[test]
    fn a_blackout_is_recorded_from_its_start_to_its_end() {
        let mut r = recorder();
        assert!(!r.note(&data("OL", "100"), 1000));
        assert!(r.note(&data("OB DISCHRG", "100"), 1010));
        assert!(r.note(&data("OB DISCHRG", "91"), 1100));
        // A reading that failed says nothing of the power.
        assert!(!r.note(&Err("no answer".into()), 1150));
        assert!(r.note(&data("OB LB", "64"), 1200));
        assert_eq!(r.blackouts[0].text(), "Ongoing, for 3 min · battery down to 64\u{a0}%");
        // Back on mains power, the battery still below its limit.
        assert!(r.note(&data("OL CHRG LB", "66"), 1730));
        assert!(!r.note(&data("OL CHRG", "67"), 1740));
        assert_eq!(
            r.blackouts,
            [Blackout {
                start: 1010,
                end: 1730,
                lowest: Some(64),
                state: State::Closed,
                first: Some(100),
                load: None,
                voltage: None,
                measured: true,
                ups: String::new(),
            }]
        );
        assert_eq!(r.blackouts[0].text(), "12 min · battery down to 64\u{a0}%");
        // The file gives back what it was given.
        assert_eq!(parse(&format(&r.blackouts)), r.blackouts);
    }

    #[test]
    fn a_calibration_is_no_blackout() {
        let mut r = recorder();
        for (status, now) in [("OL", 0), ("OB CAL DISCHRG", 10), ("OB CAL LB", 600), ("OL CHRG", 700)] {
            assert!(!r.note(&data(status, "50"), now), "{status}");
        }
        assert_eq!(r.blackouts, []);
    }

    #[test]
    fn a_blackout_keeps_what_tells_of_the_battery() {
        let reading = |load: &str, volts: &str| {
            let mut reading = data("OB", "90").unwrap();
            for (key, value) in [("ups.load", load), ("battery.voltage", volts), ("ups.model", "A\tB")] {
                reading.vars.insert(key.into(), value.into());
            }
            Ok(reading)
        };
        let mut r = recorder();
        r.note(&reading("20", "12.6"), 1000);
        r.note(&reading("20", "12.4"), 1030);
        // Past the minute: this is the voltage kept.
        r.note(&reading("40", "12.2"), 1060);
        r.note(&reading("40", "11.9"), 1090);
        r.note(&data("OL", "80"), 1095);
        let seen = &r.blackouts[0];
        assert_eq!((seen.first, seen.voltage), (Some(90), Some(12.2)));
        // 30 seconds at 20 %, 60 at 40 %.
        assert_eq!(format!("{:.2}", seen.load.unwrap()), "33.33");
        let read = &parse(&format(&r.blackouts))[0];
        assert_eq!((read.load, read.voltage, read.measured), (Some(33.33), Some(12.2), true));
        assert_eq!((&read.ups, read.ups.contains("A B")), (&seen.ups, true));
    }

    #[test]
    fn a_blackout_that_shows_the_battery_weaker_is_told_once() {
        let mut r = recorder();
        let mut told = Vec::new();
        for (day, lowest) in [(1, "80"), (2, "80"), (3, "70"), (4, "70"), (5, "70")] {
            for (seconds, status, charge) in [(0, "OB", "100"), (300, "OB", "90"), (600, "OB", lowest), (610, "OL", lowest)] {
                let mut reading = data(status, charge).unwrap();
                reading.vars.insert("ups.load".into(), "30".into());
                let over = r.over();
                r.note(&Ok(reading), day * 86400 + seconds);
                if r.over() != over && r.health(r.over()).is_worse_than(r.health(over)) {
                    told.push(day);
                }
            }
        }
        assert_eq!(told, [4]);
    }

    #[test]
    fn a_blackout_lost_sight_of_is_cut_not_stretched() {
        // The computer went off on battery, and came back an hour later on mains power.
        let mut r = recorder();
        r.note(&data("OB", "80"), 1000);
        r.note(&data("OB", "40"), 1300);
        assert!(r.note(&data("OL", "45"), 5000));
        assert_eq!((r.blackouts[0].end, r.blackouts[0].state), (1300, State::Cut));
        assert!(r.blackouts[0].text().starts_with("At least 5 min"));
        // Still on battery after as long: another blackout, as far as anyone saw.
        let mut r = recorder();
        r.note(&data("OB", "80"), 1000);
        assert!(r.note(&data("OB", "70"), 5000));
        assert_eq!(r.blackouts.len(), 2);
        assert_eq!((r.blackouts[0].state, r.blackouts[1].state), (State::Cut, State::Open));
    }

    #[test]
    fn a_sleep_is_no_time_on_battery() {
        let mut r = recorder();
        r.note(&data("OB", "100"), 1000);
        r.note(&data("OB", "30"), 1300);
        // Hibernated, and on again five minutes later: the first reading may fail, the network
        // being still to come.
        r.sleep();
        assert!(!r.note(&Err("no answer".into()), 1600));
        assert!(r.note(&data("OL CHRG", "28"), 1605));
        assert_eq!(r.blackouts.len(), 1);
        assert_eq!((r.blackouts[0].end, r.blackouts[0].state), (1300, State::Cut));
        assert_eq!(r.blackouts[0].lowest, Some(30));
        // A sleep outside a blackout changes nothing of the next one.
        r.sleep();
        assert!(!r.note(&data("OL", "90"), 5000));
        r.note(&data("OB", "90"), 5010);
        r.note(&data("OL", "80"), 5100);
        assert_eq!((r.blackouts[1].end, r.blackouts[1].state), (5100, State::Closed));
    }

    #[test]
    fn a_computer_that_was_off_was_not_on_battery() {
        let mut before = recorder();
        before.note(&data("OB", "100"), 1000);
        before.note(&data("OB", "30"), 1300);
        let go_on = |up, status| {
            let mut r = Recorder::on(before.blackouts.clone(), up);
            assert!(!r.note(&Err("no answer".into()), 1600));
            assert!(r.note(&data(status, "28"), 1605));
            r.blackouts.iter().map(|b| (b.start, b.end, b.state)).collect::<Vec<_>>()
        };
        // Turned off at the limit, and on again five minutes later: with the power back, or still away.
        assert_eq!(go_on(1550..=1600, "OL CHRG"), [(1000, 1300, State::Cut)]);
        assert_eq!(
            go_on(1550..=1600, "OB"),
            [(1000, 1300, State::Cut), (1605, 1605, State::Open)]
        );
        // With a clock that is behind.
        assert_eq!(go_on(700..=750, "OL CHRG"), [(1000, 1300, State::Cut)]);
        // Only ups-gui was started again: the computer was on all the while.
        assert_eq!(go_on(200..=1600, "OL CHRG"), [(1000, 1605, State::Closed)]);
        assert_eq!(started("cpu  1 2 3\nbtime 1550\nprocesses 9\n"), Some(1550));
        assert_eq!(started("cpu  1 2 3\n"), None);
    }

    #[test]
    fn the_file_keeps_what_reads_and_the_list_its_length() {
        let text = "10\t20\t-\tclosed\nnot a line\n30\t40\t55\tcut\n50\t60\t7\tlater\n";
        let read = parse(text);
        assert_eq!(read.len(), 2);
        assert_eq!((read[0].lowest, read[1].lowest), (None, Some(55)));
        assert_eq!(read[0].text(), "10 s");

        let mut r = recorder();
        for n in 0..(MAX_BLACKOUTS as u64 + 5) {
            r.note(&data("OB", "50"), n * 100);
            r.note(&data("OL", "50"), n * 100 + 10);
        }
        assert_eq!(r.blackouts.len(), MAX_BLACKOUTS);
        assert_eq!(r.blackouts[0].start, 500);
    }
}
