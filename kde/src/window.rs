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
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QList, QString, QStringList};
use ups_gui_core::config::{self, Config, IconStyle, ShutdownAction, ShutdownWhen};
use ups_gui_core::i18n::{self, t};
use ups_gui_core::launch::{self, Requests};
use ups_gui_core::nut::{self, Level};
use ups_gui_core::samples::{self, Measure};
use ups_gui_core::upsmon;
use ups_gui_core::view::{self, View};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Qt's string.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        /// A list of numbers, as QML takes one.
        type QList_f64 = cxx_qt_lib::QList<f64>;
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
        // Why the last reading failed, then what is missing, the steps that put it right and,
        // when there is one, another way out.
        #[qproperty(QString, error)]
        #[qproperty(QString, problem)]
        #[qproperty(QStringList, steps)]
        #[qproperty(QString, aside)]
        // The state in words, and as a level: "online", "battery", "low", "unprotected" or "unknown".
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
        // The same in words, with ≈ before a charge the driver guessed and the power of the load.
        #[qproperty(QString, charge_text, cxx_name = "chargeText")]
        #[qproperty(QString, load_text, cxx_name = "loadText")]
        // The other values of the overview: their names and, at the same places, their texts.
        #[qproperty(QStringList, labels)]
        #[qproperty(QStringList, values)]
        // The blackouts seen, newest first: when each started, in milliseconds since 1970, and at
        // the same places what there is to say of it.
        #[qproperty(QStringList, history_times, cxx_name = "historyTimes")]
        #[qproperty(QStringList, history_texts, cxx_name = "historyTexts")]
        // What they tell of the battery; empty when there are none.
        #[qproperty(QString, health)]
        // A warning to show with the overview; empty when there is none.
        #[qproperty(QString, warning)]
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

        /// A saved setting as text: host, port, ups, interval, notify, warn_runtime, shutdown,
        /// shutdown_charge, shutdown_runtime, shutdown_time, shutdown_action, icon, model, advanced,
        /// autostart; also local, by_nut (whether upsmon does the shutdown), upsmon_command, and the
        /// ends of the ranges of the numbers.
        #[qinvokable]
        fn setting(self: &Monitor, name: &QString) -> QString;

        /// The models of the table whose name has every word given.
        #[qinvokable]
        fn search(self: &Monitor, words: &QString) -> QStringList;

        /// The graph of a measure ("charge", "load" or "voltage") over the last minutes given: the
        /// times it goes from and to, the values its axis goes from and to, then the time and the
        /// value of each reading. A value that is not a number breaks the line there.
        #[qinvokable]
        fn series(self: &Monitor, measure: &QString, minutes: i32) -> QList_f64;

        /// The labels under a graph of that many minutes, evenly spaced.
        #[qinvokable]
        #[cxx_name = "timeLabels"]
        fn time_labels(self: &Monitor, minutes: i32) -> QStringList;

        /// A value of a measure in words: "87 %", "229.4 V".
        #[qinvokable]
        #[cxx_name = "valueLabel"]
        fn value_label(self: &Monitor, measure: &QString, value: f64) -> QString;

        /// An end of the axis of a measure in words: "100 %", "240 V".
        #[qinvokable]
        #[cxx_name = "endLabel"]
        fn end_label(self: &Monitor, measure: &QString, value: f64) -> QString;

        /// What the graph of a measure says, in words: the last value, the lowest and the highest.
        #[qinvokable]
        fn summary(self: &Monitor, measure: &QString, latest: f64, lowest: f64, highest: f64) -> QString;

        /// Asks the tray icon to try the shutdown, "poweroff" or "hibernate", without turning the
        /// computer off: what to say of it.
        #[qinvokable]
        #[cxx_name = "tryShutdown"]
        fn try_shutdown(self: &Monitor, action: &QString) -> QString;

        /// A fact for the page about the application: id, homepage, bugs, license, author or copyright.
        #[qinvokable]
        fn about(self: &Monitor, what: &QString) -> QString;

        /// Saves the settings, given as the names `setting` knows and the value of each, as text;
        /// one that is not named stays as it is. The answer is empty, or why saving failed.
        #[qinvokable]
        fn save(self: Pin<&mut Monitor>, names: &QStringList, values: &QStringList) -> QString;
    }

    unsafe extern "RustQt" {
        /// A later start of ups-gui asks the window to come forward, on a page when it names one.
        #[qsignal]
        #[cxx_name = "showRequested"]
        fn show_requested(self: Pin<&mut Monitor>, page: QString);
    }

    impl cxx_qt::Threading for Monitor {}
    impl cxx_qt::Initialize for Monitor {}
}

/// The requests of later starts, from `run` to the QObject that serves them.
static REQUESTS: Mutex<Option<Requests>> = Mutex::new(None);

// ---------------------------
//   MonitorRust
// ---------------------------
/// The data behind `Monitor`: one field per property, then what only Rust sees.
#[derive(Default)]
pub struct MonitorRust {
    phase: QString,
    error: QString,
    problem: QString,
    steps: QStringList,
    aside: QString,
    status: QString,
    level: QString,
    charging: bool,
    note: QString,
    advanced: bool,
    charge: i32,
    load: i32,
    charge_text: QString,
    load_text: QString,
    labels: QStringList,
    values: QStringList,
    history_times: QStringList,
    history_texts: QStringList,
    health: QString,
    warning: QString,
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
//   Qt types
// ---------------------------
/// A list of Qt strings from Rust ones.
fn list<'a>(texts: impl IntoIterator<Item = &'a String>) -> QStringList {
    texts.into_iter().map(QString::from).collect()
}

/// A percentage for the interface, where -1 stands for one the UPS does not give.
fn percent(value: Option<u8>) -> i32 {
    value.map_or(-1, i32::from)
}

/// The name the interface knows a level by.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Online => "online",
        Level::OnBattery => "battery",
        Level::LowBattery => "low",
        Level::Unprotected => "unprotected",
        Level::Unknown => "unknown",
    }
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

        // What later starts ask for crosses to the thread of the interface, as a signal.
        let requests = REQUESTS.lock().ok().and_then(|mut waiting| waiting.take());
        if let Some(requests) = requests {
            let qt_thread = self.qt_thread();
            requests.serve(move |page| {
                let _ = qt_thread.queue(move |monitor| monitor.show_requested(QString::from(&page)));
            });
        }

        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            // The window is gone when its thread no longer takes the reading.
            view::watch(saved, &changes, |view| {
                qt_thread.queue(move |monitor| monitor.show(view)).is_ok()
            });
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
        let times: Vec<String> = view.history.iter().map(|(start, _)| (start * 1000).to_string()).collect();
        self.as_mut().set_history_times(list(&times));
        self.as_mut()
            .set_history_texts(list(view.history.iter().map(|(_, text)| text)));
        self.as_mut().set_health(QString::from(&view.health));
        if let Some(error) = view.error {
            self.as_mut().set_error(QString::from(&error));
            self.as_mut().set_problem(QString::from(&view.guide.title));
            self.as_mut().set_steps(list(&view.guide.steps));
            self.as_mut().set_aside(QString::from(&view.guide.aside));
            self.as_mut().set_phase(QString::from("error"));
            return;
        }
        self.as_mut().set_status(QString::from(&view.status));
        self.as_mut().set_level(QString::from(level_name(view.level)));
        self.as_mut().set_charging(view.charging);
        self.as_mut().set_note(QString::from(&view.note));
        self.as_mut().set_charge(percent(view.charge));
        self.as_mut().set_load(percent(view.load));
        self.as_mut().set_charge_text(QString::from(&view.charge_text));
        self.as_mut().set_load_text(QString::from(&view.load_text));
        self.as_mut().set_labels(list(view.rows.iter().map(|(label, _)| label)));
        self.as_mut().set_values(list(view.rows.iter().map(|(_, text)| text)));
        self.as_mut().set_warning(QString::from(&view.warning));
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
            "warn_runtime" => saved.warn_runtime.min(config::MAX_WARN_RUNTIME).to_string(),
            "max_warn_runtime" => config::MAX_WARN_RUNTIME.to_string(),
            "shutdown" => saved.shutdown.name().to_string(),
            "shutdown_charge" => saved.shutdown_charge.to_string(),
            "min_shutdown_charge" => config::SHUTDOWN_CHARGES.0.to_string(),
            "max_shutdown_charge" => config::SHUTDOWN_CHARGES.1.to_string(),
            "shutdown_runtime" => saved.shutdown_runtime.to_string(),
            "max_shutdown_runtime" => config::SHUTDOWN_RUNTIMES.1.to_string(),
            "shutdown_time" => saved.shutdown_time.to_string(),
            "max_shutdown_time" => config::SHUTDOWN_TIMES.1.to_string(),
            "shutdown_action" => saved.shutdown_action.name().to_string(),
            "icon" => saved.icon.name().to_string(),
            "model" => saved.model.clone(),
            "autostart" => config::autostart_enabled().to_string(),
            "upsmon_command" => upsmon::COMMAND.to_string(),
            "local" => saved.is_local().to_string(),
            "by_nut" => (saved.is_local() && nut::upsmon_running()).to_string(),
            "advanced" => saved.advanced.to_string(),
            _ => String::new(),
        };
        QString::from(&text)
    }

    /// The models of the table whose name has every word given.
    fn search(&self, words: &QString) -> QStringList {
        list(&view::search(&words.to_string()))
    }

    /// Asks the tray icon to try the shutdown.
    fn try_shutdown(&self, action: &QString) -> QString {
        QString::from(launch::try_shutdown(ShutdownAction::from_name(&action.to_string())))
    }

    /// The graph of a measure over the last minutes given, as numbers in a row.
    fn series(&self, measure: &QString, minutes: i32) -> QList<f64> {
        let mut numbers = QList::default();
        let Some(measure) = Measure::from_name(&measure.to_string()) else {
            return numbers;
        };
        let to = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let from = to.saturating_sub(u64::from(minutes.unsigned_abs()) * 60);
        let chart = samples::chart(&samples::read(from), measure, from, to);
        for number in [from as f64, to as f64, chart.low, chart.high] {
            numbers.append(number);
        }
        for (at, line) in chart.lines.iter().enumerate() {
            if at > 0 {
                numbers.append(0.0);
                numbers.append(f64::NAN);
            }
            for (time, value) in line {
                numbers.append(*time as f64);
                numbers.append(*value);
            }
        }
        numbers
    }

    /// The labels under a graph of that many minutes.
    fn time_labels(&self, minutes: i32) -> QStringList {
        list(&samples::time_labels(minutes.unsigned_abs()))
    }

    /// A value of a measure in words; empty for a measure there is not.
    fn value_label(&self, measure: &QString, value: f64) -> QString {
        let text = Measure::from_name(&measure.to_string()).map_or_else(String::new, |measure| measure.label(value));
        QString::from(&text)
    }

    /// An end of the axis of a measure in words; empty for a measure there is not.
    fn end_label(&self, measure: &QString, value: f64) -> QString {
        let text = Measure::from_name(&measure.to_string()).map_or_else(String::new, |measure| measure.end_label(value));
        QString::from(&text)
    }

    /// What the graph of a measure says, in words; empty for a measure there is not.
    fn summary(&self, measure: &QString, latest: f64, lowest: f64, highest: f64) -> QString {
        let text = Measure::from_name(&measure.to_string())
            .map_or_else(String::new, |measure| measure.summary(latest, lowest, highest));
        QString::from(&text)
    }

    /// A fact for the page about the application; empty for one there is not.
    fn about(&self, what: &QString) -> QString {
        let text = match what.to_string().as_str() {
            "id" => config::APP_ID.to_string(),
            "homepage" => ups_gui_core::HOMEPAGE.to_string(),
            "bugs" => format!("{}/issues", ups_gui_core::HOMEPAGE),
            "license" => ups_gui_core::LICENSE.to_string(),
            "author" => ups_gui_core::AUTHOR.to_string(),
            "copyright" => ups_gui_core::COPYRIGHT.to_string(),
            _ => String::new(),
        };
        QString::from(&text)
    }

    /// Saves the settings and hands them to the reading thread; the answer is empty, or why
    /// saving failed.
    fn save(mut self: Pin<&mut Self>, names: &QStringList, values: &QStringList) -> QString {
        let mut cfg = self.rust().saved.clone();
        let mut autostart = config::autostart_enabled();
        for (name, value) in names.iter().zip(values.iter()) {
            let (name, value) = (name.to_string(), value.to_string());
            if name == "autostart" {
                autostart = value == "true";
            } else {
                edit(&mut cfg, &name, value);
            }
        }
        let cfg = cfg.checked();
        if let Err(e) = config::store(&cfg, autostart) {
            return QString::from(&e);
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
//   edit
// ---------------------------
/// Puts a value, as the interface gives it, into the setting of that name. One that is not a
/// number where a number goes is left for `checked` to bring within its range.
fn edit(cfg: &mut Config, name: &str, value: String) {
    let flag = value == "true";
    match name {
        "host" => cfg.host = value,
        "port" => cfg.port = value.parse().unwrap_or(0),
        "ups" => cfg.ups = value,
        "interval" => cfg.interval = value.parse().unwrap_or(0),
        "notify" => cfg.notify = flag,
        "warn_runtime" => cfg.warn_runtime = value.parse().unwrap_or(0),
        "shutdown" => cfg.shutdown = ShutdownWhen::from_name(&value),
        "shutdown_charge" => cfg.shutdown_charge = value.parse().unwrap_or(0),
        "shutdown_runtime" => cfg.shutdown_runtime = value.parse().unwrap_or(0),
        "shutdown_time" => cfg.shutdown_time = value.parse().unwrap_or(0),
        "shutdown_action" => cfg.shutdown_action = ShutdownAction::from_name(&value),
        "icon" => cfg.icon = IconStyle::from_name(&value),
        "model" => cfg.model = value,
        "advanced" => cfg.advanced = flag,
        _ => eprintln!("ups-gui-kde: no setting is named {name}"),
    }
}

// ---------------------------
//   run
// ---------------------------
/// Shows the window, on the page named (empty for the overview), until it is closed. The
/// requests of later starts are left for the QObject of the window, which Qt makes, to take.
pub fn run(page: &str, requests: Option<Requests>) -> Result<(), String> {
    if let Ok(mut waiting) = REQUESTS.lock() {
        *waiting = requests;
    }
    let code = qobject::run_window(
        &QString::from(config::APP_ID),
        &QString::from(t("app.name")),
        &QString::from(ups_gui_core::VERSION),
        &QString::from(page),
    );
    if code == 0 {
        Ok(())
    } else {
        Err("the window did not open: it needs Qt 6 with Qt Quick Controls and KDE's Kirigami".into())
    }
}
