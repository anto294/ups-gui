//! The readings kept for the graphs: the charge, the load and the input voltage of the last
//! day. The tray icon, which runs all the time, records them; the windows draw them.
//!
//! They are kept in a file of the user's state folder, one line per reading, added at its end.
//! Now and then the file is written again without the lines that are too old.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::config;
use crate::i18n::{t, tf};
use crate::nut::{Level, UpsData};

/// The file of the readings, in the state folder of ups-gui.
const FILE: &str = "samples.tsv";

/// How long a reading is kept, in seconds: the longest graph is of a day.
const KEPT: u64 = 25 * 3600;

/// Seconds between two readings kept, on mains power.
const EVERY: u64 = 60;

/// Seconds between two readings kept on battery, when every minute counts.
const EVERY_ON_BATTERY: u64 = 10;

/// How many readings are added before the old ones are dropped from the file.
const TRIM_EVERY: u32 = 240;

/// The seconds between two readings past which the line of a graph breaks: the computer slept
/// meanwhile, or ups-gui did not run. The slowest readings are five minutes apart.
const BREAK: u64 = 660;

/// The least a voltage axis spans, in volts: a steady voltage is not drawn as a storm.
const LEAST_VOLTS: f64 = 20.0;

// ---------------------------
//   Sample
// ---------------------------
/// One reading kept. A value the UPS did not give is None; a sample with no value at all marks
/// a pause in the readings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// When it was read, in seconds since 1970.
    pub time: u64,
    /// The charge of the battery, in percent.
    pub charge: Option<f64>,
    /// The load, in percent.
    pub load: Option<f64>,
    /// The input voltage, in volts.
    pub voltage: Option<f64>,
}

// ---------------------------
//   Measure
// ---------------------------
/// What a graph is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// The charge of the battery.
    Charge,
    /// The load.
    Load,
    /// The input voltage.
    Voltage,
}

// ---------------------------
//   Measure impl
// ---------------------------
impl Measure {
    /// Every measure, in the order the graphs are shown.
    pub const ALL: [Self; 3] = [Self::Charge, Self::Load, Self::Voltage];

    /// The measure as the windows name it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Charge => "charge",
            Self::Load => "load",
            Self::Voltage => "voltage",
        }
    }

    /// The measure of a name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|measure| measure.name() == name)
    }

    /// The title of its graph, in the language of the session.
    pub fn title(self) -> &'static str {
        match self {
            Self::Charge => t("value.charge"),
            Self::Load => t("value.load"),
            Self::Voltage => t("value.input"),
        }
    }

    /// A value of it in words: "87 %", "229.4 V".
    pub fn label(self, value: f64) -> String {
        match self {
            Self::Charge | Self::Load => format!("{value:.0} %"),
            Self::Voltage => format!("{value:.1} V"),
        }
    }

    /// An end of its axis in words, which is a round number: "100 %", "240 V".
    pub fn end_label(self, value: f64) -> String {
        match self {
            Self::Charge | Self::Load => format!("{value:.0} %"),
            Self::Voltage => format!("{value:.0} V"),
        }
    }

    /// What its graph says, in words, for who does not see it: the last value, the lowest and
    /// the highest.
    pub fn summary(self, latest: f64, lowest: f64, highest: f64) -> String {
        tf(
            "graph.summary",
            &[&self.label(latest), &self.label(lowest), &self.label(highest)],
        )
    }

    /// Its value in a sample.
    fn of(self, sample: &Sample) -> Option<f64> {
        match self {
            Self::Charge => sample.charge,
            Self::Load => sample.load,
            Self::Voltage => sample.voltage,
        }
    }
}

// ---------------------------
//   The file
// ---------------------------
/// Where the readings are kept.
pub(crate) fn path() -> PathBuf {
    config::state_dir().join(FILE)
}

/// A line of the file: the time, then each value or a dash.
fn line(sample: &Sample) -> String {
    let value = |v: Option<f64>| v.map_or_else(|| "-".to_string(), |v| format!("{v:.1}"));
    format!(
        "{}\t{}\t{}\t{}\n",
        sample.time,
        value(sample.charge),
        value(sample.load),
        value(sample.voltage)
    )
}

/// The samples of a text of the file, oldest first. A line that does not read is skipped: the
/// last one may be half written.
fn parse(text: &str) -> Vec<Sample> {
    let mut samples: Vec<Sample> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let time = fields.next()?.parse().ok()?;
            let mut value = || {
                let field = fields.next()?;
                Some(field.parse::<f64>().ok().filter(|v| v.is_finite()))
            };
            Some(Sample {
                time,
                charge: value()?,
                load: value()?,
                voltage: value()?,
            })
        })
        .collect();
    // The clock of the computer may have been set back.
    samples.sort_by_key(|sample| sample.time);
    samples
}

/// The samples of the file from a time on, oldest first; none when there is no file.
pub fn read(from: u64) -> Vec<Sample> {
    read_at(&path(), from)
}

/// The samples of a file from a time on.
fn read_at(path: &Path, from: u64) -> Vec<Sample> {
    let mut samples = fs::read_to_string(path).map(|text| parse(&text)).unwrap_or_default();
    samples.retain(|sample| sample.time >= from);
    samples
}

// ---------------------------
//   Recorder
// ---------------------------
/// Keeps a reading now and then, as the readings come.
pub struct Recorder {
    /// The file the readings go to.
    path: PathBuf,
    /// When the last one was kept; None before the first.
    last: Option<u64>,
    /// The level of the last one kept.
    level: Level,
    /// Whether the readings paused since: the last one failed, or ups-gui has just started.
    paused: bool,
    /// How many were added since the old ones were dropped.
    added: u32,
    /// Whether a failure to write was told already.
    failed: bool,
}

// ---------------------------
//   Recorder impl
// ---------------------------
impl Recorder {
    /// A recorder on the file of the user.
    pub fn new() -> Self {
        Self::at(path())
    }

    /// A recorder on that file.
    fn at(path: PathBuf) -> Self {
        Self {
            path,
            last: None,
            level: Level::Unknown,
            paused: true,
            added: 0,
            failed: false,
        }
    }

    /// Takes a reading, and keeps it when one is due. A failure to write is told once.
    pub fn observe(&mut self, result: &Result<UpsData, String>, now: u64) {
        let Some(lines) = self.due(result, now) else { return };
        match self.write(&lines, now) {
            Ok(()) => self.failed = false,
            Err(e) if !self.failed => {
                self.failed = true;
                eprintln!("ups-gui: {}", tf("graph.not_saved", &[&e]));
            }
            Err(_) => {}
        }
    }

    /// The lines to add for a reading; None when none is due. One is due every minute, more
    /// often on battery, and at once when the state of the power changes. A pause in the
    /// readings is marked before the reading that ends it, so that no line is drawn across it.
    fn due(&mut self, result: &Result<UpsData, String>, now: u64) -> Option<String> {
        let Ok(data) = result else {
            self.paused = true;
            return None;
        };
        let level = data.level();
        let every = if matches!(level, Level::OnBattery | Level::LowBattery) {
            EVERY_ON_BATTERY
        } else {
            EVERY
        };
        // A clock set back is no reason to wait.
        let early = self.last.is_some_and(|last| now >= last && now - last < every);
        if early && level == self.level && !self.paused {
            return None;
        }
        let sample = Sample {
            time: now,
            charge: data.number("battery.charge"),
            load: data.number("ups.load"),
            voltage: data.number("input.voltage"),
        };
        let mut lines = String::new();
        if self.paused {
            lines.push_str(&line(&Sample {
                time: now.saturating_sub(1),
                charge: None,
                load: None,
                voltage: None,
            }));
        }
        lines.push_str(&line(&sample));
        self.last = Some(now);
        self.level = level;
        self.paused = false;
        Some(lines)
    }

    /// Adds lines to the file, and now and then drops the old ones from it.
    fn write(&mut self, lines: &str, now: u64) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        if self.added.is_multiple_of(TRIM_EVERY) {
            self.trim(now)?;
        }
        self.added = self.added.wrapping_add(1);
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(lines.as_bytes())
    }

    /// Writes the file again without the samples that are too old, beside itself first and then
    /// renamed: a window never reads half of it.
    fn trim(&self, now: u64) -> io::Result<()> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Ok(());
        };
        let all = parse(&text);
        let kept: Vec<&Sample> = all
            .iter()
            .filter(|sample| sample.time + KEPT >= now && sample.time <= now)
            .collect();
        if kept.len() == all.len() {
            return Ok(());
        }
        let partial = self.path.with_extension("tsv.partial");
        fs::write(&partial, kept.into_iter().map(line).collect::<String>())?;
        fs::rename(partial, &self.path)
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
//   Chart
// ---------------------------
/// What a graph draws, in plain numbers: the windows only draw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    /// The times the graph goes from and to, in seconds since 1970.
    pub from: u64,
    /// See `from`.
    pub to: u64,
    /// The values its axis goes from and to.
    pub low: f64,
    /// See `low`.
    pub high: f64,
    /// The lines: each a run of readings with no pause in it, as times and values.
    pub lines: Vec<Vec<(u64, f64)>>,
}

// ---------------------------
//   Chart impl
// ---------------------------
impl Chart {
    /// Whether there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The last value read, when there is one.
    pub fn last(&self) -> Option<(u64, f64)> {
        self.lines.last().and_then(|line| line.last()).copied()
    }

    /// The reading nearest to a place along the graph, from 0 at its start to 1 at its end.
    pub fn nearest(&self, along: f64) -> Option<(u64, f64)> {
        let span = self.to.saturating_sub(self.from) as f64;
        let time = self.from as f64 + along.clamp(0.0, 1.0) * span;
        self.lines
            .iter()
            .flatten()
            .min_by(|a, b| (a.0 as f64 - time).abs().total_cmp(&(b.0 as f64 - time).abs()))
            .copied()
    }

    /// The lowest and the highest value read, when there is any.
    pub fn extremes(&self) -> Option<(f64, f64)> {
        let values = || self.lines.iter().flatten().map(|(_, value)| *value);
        Some((values().reduce(f64::min)?, values().reduce(f64::max)?))
    }

    /// The reading that many places after the one of a time, or before it for a negative number,
    /// and no further than the ends; the last one when no time is given. For the keyboard, which
    /// goes over a graph reading by reading.
    pub fn step(&self, time: Option<u64>, places: isize) -> Option<(u64, f64)> {
        let readings: Vec<(u64, f64)> = self.lines.iter().flatten().copied().collect();
        let end = readings.len().checked_sub(1)?;
        let at = time.map_or(end, |time| {
            let at = readings.partition_point(|reading| reading.0 < time);
            at.saturating_add_signed(places).min(end)
        });
        readings.get(at).copied()
    }
}

// ---------------------------
//   chart
// ---------------------------
/// The graph of a measure between two times, from samples in the order of their times. The
/// line breaks where the readings paused, and where the UPS did not give the value.
pub fn chart(samples: &[Sample], measure: Measure, from: u64, to: u64) -> Chart {
    let mut lines: Vec<Vec<(u64, f64)>> = Vec::new();
    let mut open = false;
    let mut before: Option<u64> = None;
    for sample in samples.iter().filter(|sample| sample.time >= from && sample.time <= to) {
        let Some(value) = measure.of(sample) else {
            open = false;
            continue;
        };
        if !open || before.is_some_and(|before| sample.time.saturating_sub(before) > BREAK) {
            lines.push(Vec::new());
        }
        if let Some(line) = lines.last_mut() {
            line.push((sample.time, value));
        }
        open = true;
        before = Some(sample.time);
    }
    let values = || lines.iter().flatten().map(|(_, value)| *value);
    let (least, most) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let (low, high) = match measure {
        // A share of the whole: the axis is the whole, and more for a load past it.
        Measure::Charge | Measure::Load => (0.0, if most > 100.0 { (most / 10.0).ceil() * 10.0 } else { 100.0 }),
        Measure::Voltage if lines.is_empty() => (220.0, 220.0 + LEAST_VOLTS),
        Measure::Voltage => {
            let low = (least / 10.0).floor() * 10.0;
            let high = (most / 10.0).ceil() * 10.0;
            let lacking = (LEAST_VOLTS - (high - low)).max(0.0);
            // What a narrow span lacks is added on both sides, in whole tens.
            let below = ((lacking / 2.0 / 10.0).ceil() * 10.0).min(low);
            (low - below, (high + lacking - below).max(high))
        }
    };
    Chart {
        from,
        to,
        low,
        high,
        lines,
    }
}

// ---------------------------
//   time_labels
// ---------------------------
/// The labels under a graph of that many minutes, from its start to now, evenly spaced.
pub fn time_labels(minutes: u32) -> Vec<String> {
    let hours = minutes / 60;
    let mut labels: Vec<String> = if minutes <= 90 {
        (1..=4)
            .rev()
            .map(|quarter| tf("graph.minutes_ago", &[&(minutes * quarter / 4)]))
            .collect()
    } else {
        let parts = if hours % 4 == 0 { 4 } else { 3 };
        (1..=parts)
            .rev()
            .map(|part| tf("graph.hours_ago", &[&(hours * part / parts)]))
            .collect()
    };
    labels.push(t("graph.now").to_string());
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A good reading with that state, charge and input voltage.
    // A Result, as `due` takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn data(status: &str, charge: &str, voltage: &str) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), status.into());
        d.vars.insert("battery.charge".into(), charge.into());
        d.vars.insert("input.voltage".into(), voltage.into());
        Ok(d)
    }

    /// A sample with that charge and no other value.
    fn sample(time: u64, charge: Option<f64>) -> Sample {
        Sample {
            time,
            charge,
            load: None,
            voltage: charge.map(|_| 230.0),
        }
    }

    #[test]
    fn a_reading_is_kept_every_minute_and_more_often_on_battery() {
        let mut r = Recorder::at(PathBuf::new());
        // The first one follows a pause: ups-gui has just started.
        let first = r.due(&data("OL", "100", "230"), 1000).unwrap();
        assert_eq!(first, "999\t-\t-\t-\n1000\t100.0\t-\t230.0\n");
        assert!(r.due(&data("OL", "100", "230"), 1030).is_none());
        assert_eq!(r.due(&data("OL", "100", "231"), 1060).unwrap(), "1060\t100.0\t-\t231.0\n");
        // The power goes: kept at once, then every ten seconds.
        assert!(r.due(&data("OB", "99", "0"), 1063).is_some());
        assert!(r.due(&data("OB", "99", "0"), 1066).is_none());
        assert!(r.due(&data("OB", "97", "0"), 1073).is_some());
        // A reading that fails is a pause, marked before the next good one.
        assert!(r.due(&Err("no answer".into()), 1076).is_none());
        assert!(r.due(&data("OB", "96", "0"), 1079).unwrap().starts_with("1078\t-\t-\t-\n"));
    }

    #[test]
    fn the_file_gives_back_what_it_was_given() {
        let kept = [sample(10, Some(87.5)), sample(20, None), sample(30, Some(88.0))];
        let text: String = kept.iter().map(line).collect();
        assert_eq!(parse(&text), kept);
        // Half a line, and lines out of order, do not spoil the rest.
        assert_eq!(parse("30\t1.0\t-\t-\n10\t2.0\t-\t-\n40\t3.").len(), 2);
        assert_eq!(parse("30\t1.0\t-\t-\n10\t2.0\t-\t-\n")[0].time, 10);
    }

    #[test]
    fn a_graph_breaks_where_the_readings_paused() {
        let samples = [
            sample(100, Some(100.0)),
            sample(160, Some(99.0)),
            sample(219, None),
            sample(220, Some(98.0)),
            sample(2000, Some(97.0)),
            sample(9000, Some(50.0)),
        ];
        let chart = chart(&samples, Measure::Charge, 0, 5000);
        assert_eq!(
            chart.lines,
            [vec![(100, 100.0), (160, 99.0)], vec![(220, 98.0)], vec![(2000, 97.0)]]
        );
        assert_eq!((chart.low, chart.high), (0.0, 100.0));
        assert_eq!(chart.last(), Some((2000, 97.0)));
        assert_eq!(chart.nearest(0.03), Some((160, 99.0)));
        assert_eq!(chart.extremes(), Some((97.0, 100.0)));

        // A steady voltage has an axis wide enough not to look like a storm.
        let volts = super::chart(&samples, Measure::Voltage, 0, 5000);
        assert_eq!((volts.low, volts.high), (220.0, 240.0));
        let none = super::chart(&[], Measure::Voltage, 0, 5000);
        assert!(none.is_empty());
        assert_eq!(none.extremes(), None);
        assert!(none.high > none.low);
    }

    #[test]
    fn the_keyboard_goes_over_a_graph_reading_by_reading() {
        let samples = [
            sample(100, Some(100.0)),
            sample(160, Some(99.0)),
            sample(219, None),
            sample(220, Some(98.0)),
        ];
        let chart = chart(&samples, Measure::Charge, 0, 300);
        // It starts from the last one, and a pause is stepped over.
        assert_eq!(chart.step(None, -1), Some((220, 98.0)));
        assert_eq!(chart.step(Some(220), -1), Some((160, 99.0)));
        assert_eq!(chart.step(Some(160), 1), Some((220, 98.0)));
        // It stops at the ends.
        assert_eq!(chart.step(Some(160), -10), Some((100, 100.0)));
        assert_eq!(chart.step(Some(220), 1), Some((220, 98.0)));
        assert_eq!(chart.step(Some(100), isize::MAX), Some((220, 98.0)));
        assert_eq!(Chart::default().step(None, 0), None);
    }

    #[test]
    fn values_and_times_are_labelled() {
        assert_eq!(Measure::Charge.label(86.6), "87 %");
        assert_eq!(Measure::Voltage.label(229.44), "229.4 V");
        assert_eq!(Measure::Voltage.end_label(240.0), "240 V");
        assert_eq!(Measure::from_name("load"), Some(Measure::Load));
        assert_eq!(
            Measure::Charge.summary(99.0, 80.4, 100.0),
            "Last reading 99 %, lowest 80 %, highest 100 %"
        );
        assert_eq!(time_labels(60), ["−60 min", "−45 min", "−30 min", "−15 min", "now"]);
        assert_eq!(time_labels(360), ["−6 h", "−4 h", "−2 h", "now"]);
        assert_eq!(time_labels(1440), ["−24 h", "−18 h", "−12 h", "−6 h", "now"]);
    }
}
