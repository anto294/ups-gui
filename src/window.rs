//! The window: a Kirigami interface (qml/Main.qml) over a QObject written here.
//!
//! `Monitor` is that QObject. It reads the UPS on a thread of its own and gives the interface
//! what to show as properties: texts already in the language of the session, numbers, lists. The
//! interface asks it for the texts of its own labels (`t`), for the saved settings (`setting`),
//! for a search of the models table (`search`), and hands it the settings to save (`save`).

// The bridge below becomes generated code over C++: with the single-instance lock, the one place
// where unsafe is allowed. cxx-qt takes no attribute on the bridge itself, so it is allowed here.
#![allow(unsafe_code)]
// Also for the generated code: it compares the f64 of a property with ==, and `save` takes one
// argument per setting. An invokable is a method of the QObject even when it reads nothing of it.
#![allow(clippy::float_cmp, clippy::too_many_arguments, clippy::unused_self)]

use std::pin::Pin;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use crate::config::{self, Config, IconStyle};
use crate::db;
use crate::i18n::{self, t};
use crate::nut::{self, Level, Reading, UpsData};

/// How many models a search of the models table offers.
const SEARCH_RESULTS: usize = 40;

/// Where ups-gui lives; its issues are where bugs are reported.
const HOMEPAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// The license of ups-gui, shown from the page about the application.
const LICENSE: &str = include_str!("../LICENSE");

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Qt's string.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Qt's list of strings.
        type QStringList = cxx_qt_lib::QStringList;

        include!("app.h");
        /// Shows the window and runs until it is closed (cpp/app.cpp).
        #[cxx_name = "runWindow"]
        fn run_window(app_id: &QString, display_name: &QString, version: &QString, page: &QString) -> i32;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        // "connecting", "ok" or "error".
        #[qproperty(QString, phase)]
        // Why the last reading failed.
        #[qproperty(QString, error)]
        // The state in words, and as a level: "online", "battery", "low" or "unknown".
        #[qproperty(QString, status)]
        #[qproperty(QString, level)]
        #[qproperty(bool, charging)]
        // What stands under the state: the model, or in the easy interface what the state means.
        #[qproperty(QString, note)]
        // Whether the interface is the advanced one.
        #[qproperty(bool, advanced)]
        // Percentages; -1 when the UPS does not give them.
        #[qproperty(i32, charge)]
        #[qproperty(i32, load)]
        #[qproperty(QString, load_power, cxx_name = "loadPower")]
        // The other values of the overview: their names and, at the same places, their texts.
        #[qproperty(QStringList, labels)]
        #[qproperty(QStringList, values)]
        // Every variable: the names and, at the same places, the values.
        #[qproperty(QStringList, keys)]
        #[qproperty(QStringList, vars)]
        // The model in the models table, and whether any value shown was not reported by the UPS.
        #[qproperty(QString, database)]
        #[qproperty(bool, estimated)]
        // "name@host", and when it was read, in milliseconds since 1970.
        #[qproperty(QString, source)]
        #[qproperty(f64, updated)]
        // For the settings: the UPSes of the server, the models that fit, the one told by itself.
        #[qproperty(QStringList, available)]
        #[qproperty(QStringList, candidates)]
        #[qproperty(QString, auto_model, cxx_name = "autoModel")]
        type Monitor = super::MonitorRust;

        /// The text of a key of i18n/, in the language of the session.
        #[qinvokable]
        fn t(self: &Monitor, key: &QString) -> QString;

        /// A saved setting as text: host, port, ups, interval, notify, icon, model, advanced, autostart, local.
        #[qinvokable]
        fn setting(self: &Monitor, name: &QString) -> QString;

        /// The models of the table whose name has every word given.
        #[qinvokable]
        fn search(self: &Monitor, words: &QString) -> QStringList;

        /// A fact for the page about the application: id, homepage, bugs or license.
        #[qinvokable]
        fn about(self: &Monitor, what: &QString) -> QString;

        /// Saves the settings; the answer is empty, or why saving failed.
        #[qinvokable]
        fn save(
            self: Pin<&mut Monitor>,
            host: &QString,
            port: i32,
            ups: &QString,
            interval: i32,
            notify: bool,
            autostart: bool,
            icon: &QString,
            model: &QString,
            advanced: bool,
        ) -> QString;
    }

    impl cxx_qt::Threading for Monitor {}
    impl cxx_qt::Initialize for Monitor {}
}

// ---------------------------
//   MonitorRust
// ---------------------------
/// The data behind `Monitor`: one field per property, then what only Rust sees.
#[derive(Default)]
pub struct MonitorRust {
    phase: QString,
    error: QString,
    status: QString,
    level: QString,
    charging: bool,
    note: QString,
    advanced: bool,
    charge: i32,
    load: i32,
    load_power: QString,
    labels: QStringList,
    values: QStringList,
    keys: QStringList,
    vars: QStringList,
    database: QString,
    estimated: bool,
    source: QString,
    updated: f64,
    available: QStringList,
    candidates: QStringList,
    auto_model: QString,
    /// The settings on disk.
    saved: Config,
    /// Sends saved settings to the reading thread.
    apply: Option<Sender<Config>>,
}

// ---------------------------
//   View
// ---------------------------
/// What one reading gives the interface, in plain Rust types: built on the reading thread, it
/// crosses to the thread of the interface, where the Qt types are made.
#[derive(Default)]
struct View {
    error: Option<String>,
    status: String,
    level: &'static str,
    charging: bool,
    note: String,
    advanced: bool,
    charge: i32,
    load: i32,
    load_power: String,
    rows: Vec<(String, String)>,
    vars: Vec<(String, String)>,
    database: String,
    estimated: bool,
    source: String,
    available: Option<Vec<String>>,
    candidates: Vec<String>,
    auto_model: String,
}

// ---------------------------
//   View impl
// ---------------------------
impl View {
    /// The view of a reading, or of its failure.
    fn new(result: Result<Reading, String>, cfg: &Config) -> Self {
        let reading = match result {
            Ok(reading) => reading,
            Err(error) => {
                return Self {
                    advanced: cfg.advanced,
                    error: Some(error),
                    level: "unknown",
                    charge: -1,
                    load: -1,
                    ..Self::default()
                }
            }
        };
        let data = &reading.data;
        let percent = |key: &str| data.number(key).map_or(-1, |v| v.round().clamp(0.0, 100.0) as i32);
        Self {
            error: None,
            status: if cfg.advanced {
                data.status_text()
            } else {
                data.plain_state().0
            },
            level: match data.level() {
                Level::Online => "online",
                Level::OnBattery => "battery",
                Level::LowBattery => "low",
                Level::Unknown => "unknown",
            },
            charging: data.has_flag("CHRG"),
            note: if cfg.advanced { data.model() } else { data.plain_state().1 },
            advanced: cfg.advanced,
            charge: percent("battery.charge"),
            // The easy interface has the charge and the time on battery, and no more.
            load: if cfg.advanced { percent("ups.load") } else { -1 },
            load_power: data.load_power_text().unwrap_or_default(),
            rows: rows(data, cfg.advanced),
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
}

// ---------------------------
//   rows
// ---------------------------
/// The values of the overview below the bars: the name of each and its text, for those the UPS
/// gives. The easy interface has one, the time on battery.
fn rows(data: &UpsData, advanced: bool) -> Vec<(String, String)> {
    if !advanced {
        return data
            .runtime_text()
            .map(|text| (t("easy.runtime").to_string(), text))
            .into_iter()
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
    .collect()
}

// ---------------------------
//   Qt types
// ---------------------------
/// A list of Qt strings from Rust ones.
fn list<'a>(texts: impl IntoIterator<Item = &'a String>) -> QStringList {
    texts.into_iter().map(QString::from).collect()
}

/// Milliseconds since 1970, as JavaScript counts time.
fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

// ---------------------------
//   Monitor: starting
// ---------------------------
impl cxx_qt::Initialize for qobject::Monitor {
    /// Loads the settings and starts the reading thread, which hands each reading to the interface.
    fn initialize(mut self: Pin<&mut Self>) {
        let saved = Config::load();
        let (apply, changes) = mpsc::channel::<Config>();
        self.as_mut().set_phase(QString::from("connecting"));
        self.as_mut().set_advanced(saved.advanced);
        self.as_mut().set_charge(-1);
        self.as_mut().set_load(-1);
        {
            let mut rust = self.as_mut().rust_mut();
            rust.saved = saved.clone();
            rust.apply = Some(apply);
        }

        let qt_thread = self.qt_thread();
        let mut cfg = saved;
        thread::spawn(move || loop {
            let mut result = nut::fetch(&cfg.host, cfg.port, &cfg.ups);
            if let Ok(reading) = &mut result {
                db::complete(&mut reading.data, &cfg.model);
            }
            // The models table is searched here, once per reading, and never while drawing.
            let view = View::new(result, &cfg);
            // The window is gone when its thread no longer takes the reading.
            if qt_thread.queue(move |monitor| monitor.show(view)).is_err() {
                break;
            }
            match changes.recv_timeout(Duration::from_secs(cfg.interval.clamp(1, 300))) {
                Ok(new_cfg) => cfg = new_cfg,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        });
    }
}

// ---------------------------
//   Monitor impl
// ---------------------------
impl qobject::Monitor {
    /// Puts a reading into the properties. A property that did not change is not signalled, so
    /// the interface redraws only what moved.
    fn show(mut self: Pin<&mut Self>, view: View) {
        self.as_mut().set_advanced(view.advanced);
        if let Some(error) = view.error {
            self.as_mut().set_error(QString::from(&error));
            self.as_mut().set_phase(QString::from("error"));
            return;
        }
        self.as_mut().set_status(QString::from(&view.status));
        self.as_mut().set_level(QString::from(view.level));
        self.as_mut().set_charging(view.charging);
        self.as_mut().set_note(QString::from(&view.note));
        self.as_mut().set_charge(view.charge);
        self.as_mut().set_load(view.load);
        self.as_mut().set_load_power(QString::from(&view.load_power));
        self.as_mut().set_labels(list(view.rows.iter().map(|(label, _)| label)));
        self.as_mut().set_values(list(view.rows.iter().map(|(_, text)| text)));
        self.as_mut().set_keys(list(view.vars.iter().map(|(key, _)| key)));
        self.as_mut().set_vars(list(view.vars.iter().map(|(_, value)| value)));
        self.as_mut().set_database(QString::from(&view.database));
        self.as_mut().set_estimated(view.estimated);
        self.as_mut().set_source(QString::from(&view.source));
        self.as_mut().set_updated(now_ms());
        if let Some(available) = &view.available {
            self.as_mut().set_available(list(available));
        }
        self.as_mut().set_candidates(list(&view.candidates));
        self.as_mut().set_auto_model(QString::from(&view.auto_model));
        self.as_mut().set_phase(QString::from("ok"));
    }

    /// The text of a key of i18n/; the key itself when there is none.
    fn t(&self, key: &QString) -> QString {
        let key = key.to_string();
        QString::from(i18n::text(&key).unwrap_or(&key))
    }

    /// A saved setting as text.
    fn setting(&self, name: &QString) -> QString {
        let saved = &self.rust().saved;
        let text = match name.to_string().as_str() {
            "host" => saved.host.clone(),
            "port" => saved.port.to_string(),
            "ups" => saved.ups.clone(),
            "interval" => saved.interval.clamp(1, 300).to_string(),
            "notify" => saved.notify.to_string(),
            "icon" => saved.icon.name().to_string(),
            "model" => saved.model.clone(),
            "autostart" => config::autostart_enabled().to_string(),
            "local" => saved.is_local().to_string(),
            "advanced" => saved.advanced.to_string(),
            _ => String::new(),
        };
        QString::from(&text)
    }

    /// The models of the table whose name has every word given.
    fn search(&self, words: &QString) -> QStringList {
        let found: Vec<String> = db::search(&words.to_string(), SEARCH_RESULTS)
            .into_iter()
            .map(db::Model::name)
            .collect();
        list(&found)
    }

    /// A fact for the page about the application; empty for one there is not.
    fn about(&self, what: &QString) -> QString {
        let text = match what.to_string().as_str() {
            "id" => config::APP_ID.to_string(),
            "homepage" => HOMEPAGE.to_string(),
            "bugs" => format!("{HOMEPAGE}/issues"),
            "license" => LICENSE.to_string(),
            _ => String::new(),
        };
        QString::from(&text)
    }

    /// Saves the settings and hands them to the reading thread; the answer is empty, or why
    /// saving failed.
    fn save(
        mut self: Pin<&mut Self>,
        host: &QString,
        port: i32,
        ups: &QString,
        interval: i32,
        notify: bool,
        autostart: bool,
        icon: &QString,
        model: &QString,
        advanced: bool,
    ) -> QString {
        let host = host.to_string().trim().to_string();
        let cfg = Config {
            host: if host.is_empty() {
                config::LOCAL_HOST.to_string()
            } else {
                host
            },
            port: u16::try_from(port).ok().filter(|p| *p > 0).unwrap_or(config::DEFAULT_PORT),
            ups: ups.to_string(),
            interval: u64::try_from(interval.clamp(1, 300)).unwrap_or(5),
            notify,
            icon: IconStyle::from_name(&icon.to_string()),
            model: model.to_string(),
            advanced,
        };
        if let Err(e) = cfg.save().and_then(|()| config::set_autostart(autostart)) {
            return QString::from(&i18n::tf("settings.save_failed", &[&e]));
        }
        let mut rust = self.as_mut().rust_mut();
        if let Some(apply) = &rust.apply {
            let _ = apply.send(cfg.clone());
        }
        rust.saved = cfg;
        QString::default()
    }
}

// ---------------------------
//   run
// ---------------------------
/// Shows the window, on the page named (empty for the overview), until it is closed.
pub fn run(page: &str) -> Result<(), String> {
    let code = qobject::run_window(
        &QString::from(config::APP_ID),
        &QString::from(t("app.name")),
        &QString::from(env!("CARGO_PKG_VERSION")),
        &QString::from(page),
    );
    if code == 0 {
        Ok(())
    } else {
        Err("the window did not open: it needs Qt 6 with Qt Quick Controls and KDE's Kirigami".into())
    }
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
        );
        assert_eq!((view.level, view.charging, view.charge, view.load), ("online", true, 87, -1));
        assert_eq!(view.source, "u@nas");
        assert_eq!(
            view.rows,
            [
                ("Estimated runtime".to_string(), "≈ 10 min".to_string()),
                ("Input voltage".to_string(), "229.4 V".to_string())
            ]
        );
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
        );
        assert_eq!(easy.status, "The power is out");
        assert_eq!((easy.charge, easy.load), (60, -1));
        assert_eq!(easy.rows, [("Time on battery".to_string(), "15 min".to_string())]);

        let failed = View::new(Err("no answer".into()), &Config::default());
        assert_eq!(failed.error.as_deref(), Some("no answer"));
    }
}
