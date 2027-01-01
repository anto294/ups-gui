//! What a window shows: one reading of the UPS turned into the texts, numbers and lists of the
//! interface, the same for every toolkit. The windows only draw it.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use crate::config::Config;
use crate::db;
use crate::guide::{self, Guide};
use crate::health::Health;
use crate::history;
use crate::i18n::t;
use crate::nut::{self, Failure, Level, Reading, UpsData};
use crate::shutdown::{Allowed, NutLimit, Readiness};

/// How many models a search of the models table offers.
const SEARCH_RESULTS: usize = 40;

// ---------------------------
//   View
// ---------------------------
/// What one reading gives the interface, in plain Rust types. It is built on the reading thread
/// and crosses to the thread of the interface, where the types of the toolkit are made.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Why the reading failed; None for a good one. The fields after the next are those of a good one.
    pub error: Option<String>,
    /// For a failed reading, what is missing and how to put it right.
    pub guide: Guide,
    /// The state in words: those of upsd, or in the easy interface plain ones.
    pub status: String,
    /// The state as a level, for the colour and the icon.
    pub level: Level,
    /// Whether the battery is charging.
    pub charging: bool,
    /// What stands under the state: the model, or in the easy interface what the state means.
    pub note: String,
    /// Whether the interface is the advanced one.
    pub advanced: bool,
    /// The charge of the battery, in percent; None when the UPS does not give it.
    pub charge: Option<u8>,
    /// The load, in percent; None when the UPS does not give it, and in the easy interface.
    pub load: Option<u8>,
    /// The charge in words: "87 %", or "≈ 87 %" for one the driver guessed.
    pub charge_text: String,
    /// The load in words, with the power it draws when that is known: "23 % · ≈ 152 VA".
    pub load_text: String,
    /// The other values of the overview: the name of each and its text.
    pub rows: Vec<(String, String)>,
    /// The blackouts seen, newest first: when each started, in seconds since 1970, and what
    /// there is to say of it.
    pub history: Vec<(u64, String)>,
    /// What the blackouts tell of the battery; empty until there are blackouts.
    pub health: String,
    /// A warning to show with the overview; empty when there is none. It says that nothing will
    /// shut this computer down when the battery runs out, or what would get in the way.
    pub warning: String,
    /// Whether this computer shuts down by itself, and when, in a few words.
    pub shutdown: String,
    /// When NUT shuts it down; None when it does not.
    pub by_nut: Option<NutLimit>,
    /// Whether the upsmon of this computer watches the UPS; None when nothing tells.
    pub watched: Option<bool>,
    /// Every variable and its value; one the UPS did not report has ≈ before it.
    pub vars: Vec<(String, String)>,
    /// The model the models table knows the UPS as; empty when it does not.
    pub database: String,
    /// Whether any value shown was not reported by the UPS.
    pub estimated: bool,
    /// The UPS and its server: "name@host".
    pub source: String,
    /// Every UPS of the server; None when the reading failed, and the last list still stands.
    pub available: Option<Vec<String>>,
    /// The models of the table that fit the UPS, for the settings.
    pub candidates: Vec<String>,
    /// The model the table tells by itself; empty when it cannot.
    pub auto_model: String,
}

// ---------------------------
//   View impl
// ---------------------------
impl View {
    /// The view of a reading, or of its failure. `ready` says what there is on this
    /// computer to shut it down when the battery runs out.
    pub fn new(result: Result<Reading, Failure>, cfg: &Config, ready: Readiness) -> Self {
        let reading = match result {
            Ok(reading) => reading,
            Err(failure) => return Self::failed(failure.text.clone(), guide::guide(&failure, cfg), cfg),
        };
        let data = &reading.data;
        let percent = |key: &str| data.number(key).map(|v| v.round().clamp(0.0, 100.0) as u8);
        Self {
            error: None,
            guide: Guide::default(),
            status: if cfg.advanced {
                data.status_text()
            } else {
                data.plain_state().0
            },
            level: data.level(),
            charging: data.is_charging(),
            note: if cfg.advanced { data.model() } else { data.plain_state().1 },
            advanced: cfg.advanced,
            charge: percent("battery.charge"),
            // The easy interface has the charge and the time on battery, and no more.
            load: percent("ups.load").filter(|_| cfg.advanced),
            charge_text: data.charge_text().unwrap_or_default(),
            load_text: data.load_text().unwrap_or_default(),
            rows: rows(data, cfg.advanced, ready.text(cfg, data)),
            history: Vec::new(),
            health: String::new(),
            warning: ready.warning(cfg, data),
            shutdown: ready.text(cfg, data),
            by_nut: (ready.watches(data) && cfg.is_local()).then(|| NutLimit::of(data)),
            watched: data.watched,
            vars: data
                .vars
                .iter()
                .map(|(key, value)| {
                    let value = if data.is_estimated(key) {
                        format!("≈ {value}")
                    } else {
                        value.clone()
                    };
                    (key.clone(), value)
                })
                .collect(),
            database: data.database.clone().unwrap_or_default(),
            estimated: !data.estimated.is_empty(),
            source: format!("{}@{}", data.name, cfg.host),
            auto_model: db::resolve(data, "").map(db::Model::name).unwrap_or_default(),
            candidates: db::candidates(data).into_iter().map(db::Model::name).collect(),
            available: Some(reading.available),
        }
    }

    /// Says what the blackouts tell of the battery: with them, and for a battery at its end in the
    /// overview too, unless a warning on the shutdown is there already.
    fn tell_health(&mut self, health: Health) {
        if self.history.is_empty() {
            return;
        }
        self.health = health.text();
        if health.is_worn() && self.error.is_none() && self.warning.is_empty() {
            self.warning.clone_from(&self.health);
        }
    }

    /// Says that the settings cannot be read, for that reason: before anything else, since what
    /// is shown may not be of the server the user chose, and the shutdown is off.
    fn tell_unreadable(&mut self, error: &str) {
        if self.error.is_some() {
            self.guide = guide::unreadable(error);
        } else {
            self.warning = format!("{}: {error}. {}", t("guide.unreadable"), t("guide.unreadable_off"));
        }
    }

    /// The view of a reading that failed, with the way out of it.
    fn failed(error: String, guide: Guide, cfg: &Config) -> Self {
        Self {
            error: Some(error),
            guide,
            status: String::new(),
            level: Level::Unknown,
            charging: false,
            note: String::new(),
            advanced: cfg.advanced,
            charge: None,
            load: None,
            charge_text: String::new(),
            load_text: String::new(),
            rows: Vec::new(),
            history: Vec::new(),
            health: String::new(),
            warning: String::new(),
            shutdown: String::new(),
            by_nut: None,
            watched: None,
            vars: Vec::new(),
            database: String::new(),
            estimated: false,
            source: String::new(),
            available: None,
            candidates: Vec::new(),
            auto_model: String::new(),
        }
    }
}

// ---------------------------
//   rows
// ---------------------------
/// The values of the overview below the bars: the name of each and its text, for those the UPS
/// gives, and last whether this computer shuts down by itself. The easy interface has the time
/// on battery alone before that.
fn rows(data: &UpsData, advanced: bool, shutdown: String) -> Vec<(String, String)> {
    let shutdown = (t("shutdown.label").to_string(), shutdown);
    if !advanced {
        return data
            .runtime_text()
            .map(|text| (t("easy.runtime").to_string(), text))
            .into_iter()
            .chain([shutdown])
            .collect();
    }
    let number = |keys: &[&str], unit: &str| keys.iter().find_map(|key| data.number(key)).map(|v| format!("{v:.1} {unit}"));
    [
        ("value.runtime", data.runtime_text()),
        ("value.recharge", data.charge_time_text()),
        ("value.input", number(&["input.voltage"], "V")),
        ("value.output", number(&["output.voltage"], "V")),
        ("value.battery", number(&["battery.voltage"], "V")),
        ("value.frequency", number(&["input.frequency", "output.frequency"], "Hz")),
        ("value.temperature", number(&["ups.temperature", "battery.temperature"], "°C")),
    ]
    .into_iter()
    .filter_map(|(label, text)| Some((t(label).to_string(), text?)))
    .chain([shutdown])
    .collect()
}

// ---------------------------
//   watch
// ---------------------------
/// Reads the UPS again and again, on the thread that calls it, and hands each reading to `show`
/// as a view. Settings that arrive on `changes` take effect at once. It returns when `show`
/// answers false, the window being gone, or when the other end of `changes` is.
pub fn watch(mut cfg: Config, changes: &Receiver<Config>, mut show: impl FnMut(View) -> bool) {
    let mut blackouts = history::Reader::default();
    // Asked once, and again when the settings change: it starts a program.
    let mut allowed = Allowed::ask(&cfg);
    loop {
        let mut result = nut::fetch(&cfg.host, cfg.port, &cfg.ups);
        if let Ok(reading) = &mut result {
            db::complete(&mut reading.data, &cfg.model);
        }
        // The models table is searched here, once per reading, and never while drawing.
        let mut view = View::new(result, &cfg, Readiness::now(allowed));
        view.history = blackouts.rows().to_vec();
        view.tell_health(blackouts.health());
        if let Err(error) = Config::read() {
            view.tell_unreadable(&error);
        }
        if !show(view) {
            return;
        }
        match changes.recv_timeout(Duration::from_secs(cfg.interval.clamp(1, 300))) {
            Ok(new_cfg) => {
                cfg = new_cfg;
                allowed = Allowed::ask(&cfg);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------
//   search
// ---------------------------
/// The names of the models of the table that have every word given, for the settings.
pub fn search(words: &str) -> Vec<String> {
    db::search(words, SEARCH_RESULTS).into_iter().map(db::Model::name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_has_what_the_ups_gives_and_no_more() {
        let mut data = UpsData {
            name: "u".into(),
            ..UpsData::default()
        };
        for (key, value) in [
            ("ups.status", "OL CHRG"),
            ("battery.charge", "87.4"),
            ("input.voltage", "229.44"),
        ] {
            data.vars.insert(key.into(), value.into());
        }
        data.add("battery.runtime", "600".into());
        let view = View::new(
            Ok(Reading {
                data,
                available: vec!["u".into()],
            }),
            &Config {
                host: "nas".into(),
                advanced: true,
                ..Config::default()
            },
            Readiness {
                upsmon: true,
                ..Readiness::default()
            },
        );
        assert_eq!(
            (view.level, view.charging, view.charge, view.load),
            (Level::Online, true, Some(87), None)
        );
        assert_eq!(view.charge_text, "87\u{a0}%");
        assert_eq!(view.source, "u@nas");
        // The upsmon of this computer, for a UPS of another one: not to be changed from here.
        assert_eq!(
            (view.shutdown.as_str(), view.by_nut),
            ("When the battery is almost empty", None)
        );
        assert_eq!(
            view.rows,
            [
                ("Estimated runtime".to_string(), "≈ 10 min".to_string()),
                ("Input voltage".to_string(), "229.4 V".to_string()),
                (
                    "Automatic shutdown".to_string(),
                    "When the battery is almost empty".to_string()
                )
            ]
        );
        assert_eq!(view.warning, "");
        assert!(view.estimated);
        assert!(view.vars.contains(&("battery.runtime".to_string(), "≈ 600".to_string())));
        assert_eq!((view.status.as_str(), view.note.as_str()), ("On line, charging", "u"));

        // The easy interface: the state in plain words, the charge and the time on battery.
        let mut data = UpsData::default();
        for (key, value) in [
            ("ups.status", "OB"),
            ("battery.charge", "60"),
            ("ups.load", "20"),
            ("battery.runtime", "900"),
        ] {
            data.vars.insert(key.into(), value.into());
        }
        let easy = View::new(
            Ok(Reading {
                data,
                available: Vec::new(),
            }),
            &Config::default(),
            Readiness::default(),
        );
        assert_eq!(easy.status, "The power is out");
        assert_eq!((easy.charge, easy.load), (Some(60), None));
        // Without upsmon, and with no choice made in the settings, nothing shuts this computer down: the view says so, and warns.
        assert_eq!(
            easy.rows,
            [
                ("Time on battery".to_string(), "15 min".to_string()),
                ("Automatic shutdown".to_string(), "Not active".to_string())
            ]
        );
        assert!(easy.warning.contains("will not shut down by itself"));

        let failure = Failure {
            cause: nut::Cause::Other,
            text: "no answer".into(),
        };
        let failed = View::new(Err(failure), &Config::default(), Readiness::default());
        assert_eq!(failed.error.as_deref(), Some("no answer"));
        assert_eq!(failed.guide.title, "UPS unreachable");
        assert_eq!(failed.available, None);

        // Settings that cannot be read come before anything else there is to say.
        let mut failed = failed;
        failed.tell_unreadable("line 2");
        assert_eq!(failed.guide.title, "The settings cannot be read");
        assert!(failed.guide.steps[0].contains("config.toml right: line 2"));
        let mut easy = easy;
        easy.tell_unreadable("line 2");
        assert!(easy.warning.contains("line 2") && easy.warning.contains("does not shut"));
    }
}
