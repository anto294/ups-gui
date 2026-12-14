//! The blackouts ups-gui has seen: when the power went, for how long, and how far down the
//! battery came. The tray icon, which runs all the time, records them; the windows show them.
//!
//! They are kept in a small file of the user's state folder, one line per blackout, written
//! again whole at each change: a reader never finds half of it.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::config;
use crate::i18n::tf;
use crate::nut::{self, Level, UpsData};

/// The file of the blackouts, in the state folder of ups-gui.
const FILE: &str = "blackouts.tsv";

/// How many blackouts are kept: the oldest go.
const MAX_BLACKOUTS: usize = 200;

/// How long, in seconds, a blackout may go unseen and still be the same one. Past that the
/// computer was off, or ups-gui was: what happened meanwhile is not known.
const STALE: u64 = 600;

// ---------------------------
//   Blackout
// ---------------------------
/// One blackout. The times are seconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blackout {
    /// When the UPS was first seen on battery.
    pub start: u64,
    /// When it was last seen on battery, or when it was seen back on mains power.
    pub end: u64,
    /// The lowest charge seen, in percent, when the UPS gives a charge.
    pub lowest: Option<u8>,
    /// How it ended, as far as ups-gui saw.
    pub state: State,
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
fn path() -> PathBuf {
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
            Some(Blackout {
                start,
                end,
                lowest,
                state,
            })
        })
        .collect()
}

/// The text of the file for these blackouts: start, end, lowest charge (- for none), state.
fn format(blackouts: &[Blackout]) -> String {
    let mut text = String::new();
    for b in blackouts {
        let lowest = b.lowest.map_or_else(|| "-".to_string(), |charge| charge.to_string());
        // Writing to a string cannot fail.
        let _ = writeln!(text, "{}\t{}\t{lowest}\t{}", b.start, b.end, b.state.name());
    }
    text
}

/// Writes the file, beside itself first and then renamed.
fn save(blackouts: &[Blackout]) -> io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("tsv.partial");
    fs::write(&partial, format(blackouts))?;
    fs::rename(partial, path)
}

// ---------------------------
//   Recorder
// ---------------------------
/// Records the blackouts, from one reading to the next.
pub struct Recorder {
    /// The blackouts on file, oldest first.
    blackouts: Vec<Blackout>,
}

// ---------------------------
//   Recorder impl
// ---------------------------
impl Recorder {
    /// A recorder that goes on from the file.
    pub fn new() -> Self {
        Self {
            blackouts: fs::read_to_string(path()).map(|text| parse(&text)).unwrap_or_default(),
        }
    }

    /// Takes a reading, at a time in seconds since 1970, and writes the file when the reading
    /// changes the history. A failure to write is only logged: the next change tries again.
    pub fn observe(&mut self, result: &Result<UpsData, String>, now: u64) {
        if self.note(result, now) {
            if let Err(e) = save(&self.blackouts) {
                eprintln!("ups-gui: {}", tf("history.not_saved", &[&e]));
            }
        }
    }

    /// Takes a reading into the list; true when the list changed. A reading that failed says
    /// nothing of the power, and changes nothing.
    fn note(&mut self, result: &Result<UpsData, String>, now: u64) -> bool {
        let Ok(data) = result else { return false };
        let on_battery = matches!(data.level(), Level::OnBattery | Level::LowBattery);
        let charge = data.charge_percent();

        // A blackout left open and not seen for long is one ups-gui lost sight of.
        let mut changed = false;
        if let Some(open) = self.blackouts.last_mut().filter(|b| b.state == State::Open) {
            if now.saturating_sub(open.end) > STALE {
                open.state = State::Cut;
            } else if on_battery {
                open.end = now;
                open.lowest = match (open.lowest, charge) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            } else {
                open.end = now;
                open.state = State::Closed;
            }
            changed = true;
        }
        let open = self.blackouts.last().is_some_and(|b| b.state == State::Open);
        if on_battery && !open {
            self.blackouts.push(Blackout {
                start: now,
                end: now,
                lowest: charge,
                state: State::Open,
            });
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
            self.rows = blackouts.iter().rev().map(|b| (b.start, b.text())).collect();
        }
        &self.rows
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
        Recorder { blackouts: Vec::new() }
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
        assert_eq!(r.blackouts[0].text(), "Ongoing, for 3 min · battery down to 64 %");
        assert!(r.note(&data("OL CHRG", "66"), 1730));
        assert!(!r.note(&data("OL CHRG", "67"), 1740));
        assert_eq!(
            r.blackouts,
            [Blackout {
                start: 1010,
                end: 1730,
                lowest: Some(64),
                state: State::Closed
            }]
        );
        assert_eq!(r.blackouts[0].text(), "12 min · battery down to 64 %");
        // The file gives back what it was given.
        assert_eq!(parse(&format(&r.blackouts)), r.blackouts);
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
