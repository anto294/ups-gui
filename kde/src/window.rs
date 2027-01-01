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
// Its properties are as many as the interface needs, whatever their type.
#![allow(
    clippy::float_cmp,
    clippy::struct_excessive_bools,
    clippy::too_many_arguments,
    clippy::unused_self
)]

use std::pin::Pin;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QList, QString, QStringList};
use ups_gui_core::config::{self, Config, IconStyle, ShutdownAction, ShutdownWhen, SHUTDOWN_CHARGES, SHUTDOWN_TIMES};
use ups_gui_core::i18n::{self, t, tf};
use ups_gui_core::launch::{self, Requests};
use ups_gui_core::nut::Level;
use ups_gui_core::report;
use ups_gui_core::samples::{self, Measure};
use ups_gui_core::setup::{self, Outcome, Plan, Proof, When};
use ups_gui_core::shutdown::{self, NutLimit};
use ups_gui_core::upsmon;
use ups_gui_core::usb::{self, Device};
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
        /// Has Qt use the token of a click the next time the window asks to come forward (cpp/app.cpp).
        #[cxx_name = "useActivationToken"]
        fn use_activation_token(token: &QString);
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
        // Whether the guided setup is the way out of it.
        #[qproperty(bool, setup_offered, cxx_name = "setupOffered")]
        // Whether a repair of NUT is a way out of it.
        #[qproperty(bool, repair_offered, cxx_name = "repairOffered")]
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
        // Whether this computer shuts down by itself, and when, in a few words.
        #[qproperty(QString, shutdown)]
        // "name@host", and when it was read, in milliseconds since 1970.
        #[qproperty(QString, source)]
        #[qproperty(f64, updated)]
        // For the settings: the UPSes of the server, the models that fit, the one told by itself.
        #[qproperty(QStringList, available)]
        #[qproperty(QStringList, candidates)]
        #[qproperty(QString, auto_model, cxx_name = "autoModel")]
        // For the guided setup: the UPSes plugged in by USB, then how far it is, "", "working",
        // "done", "partly" or "failed", the step it is at, and what went wrong.
        #[qproperty(QStringList, found)]
        #[qproperty(QString, setup_phase, cxx_name = "setupPhase")]
        #[qproperty(QString, setup_step, cxx_name = "setupStep")]
        #[qproperty(QString, setup_problem, cxx_name = "setupProblem")]
        // For the repair of NUT: "", "working", "done" or "failed", the step it is at, and what
        // went wrong.
        #[qproperty(QString, repair_phase, cxx_name = "repairPhase")]
        #[qproperty(QString, repair_step, cxx_name = "repairStep")]
        #[qproperty(QString, repair_problem, cxx_name = "repairProblem")]
        // The trial at its end: "charging", "ready", "out" or "done", and what to do.
        #[qproperty(QString, proof)]
        #[qproperty(QString, proof_text, cxx_name = "proofText")]
        // The report for an issue, empty until it is written, and what came of saving it.
        #[qproperty(QString, report)]
        #[qproperty(QString, report_saved, cxx_name = "reportSaved")]
        type Monitor = super::MonitorRust;

        /// The text of a key of i18n/, in the language of the session.
        #[qinvokable]
        fn t(self: &Monitor, key: &QString) -> QString;

        /// A saved setting as text: host, port, ups, interval, notify, warn_runtime, save_power,
        /// shutdown, shutdown_charge, shutdown_runtime, shutdown_time, shutdown_action, icon, model, advanced,
        /// autostart; also local, by_nut (whether NUT does the shutdown), nut_choice and nut_too
        /// (that it does, alone or beside ups-gui, in words), can_ask (whether the guided setup can
        /// ask again when to shut down), first_start, upsmon_command, and the ends of the ranges
        /// of the numbers.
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

        /// Ends the tray icon, as the user asked: its notifications, and the shutdown it does.
        #[qinvokable]
        #[cxx_name = "quitIcon"]
        fn quit_icon(self: &Monitor);

        /// A fact about the application: id, homepage, bugs, issue_page (where a problem is told),
        /// license, author or copyright.
        #[qinvokable]
        fn about(self: &Monitor, what: &QString) -> QString;

        /// Looks for the UPSes plugged into this computer by USB, for the guided setup.
        #[qinvokable]
        #[cxx_name = "findUps"]
        fn find_ups(self: Pin<&mut Monitor>);

        /// When to offer to shut down, with the UPS found at that place, or -1 for one of another
        /// computer: "charge", "time", "low" or "never", then the charge in percent and the time in
        /// minutes. It may be never only for who asks for the question again.
        #[qinvokable]
        fn offered(self: &Monitor, at: i32, again: bool) -> QStringList;

        /// Whether the charge of the UPS found at that place is a guess.
        #[qinvokable]
        #[cxx_name = "guessesCharge"]
        fn guesses_charge(self: &Monitor, at: i32) -> bool;

        /// What the setup is going to do for the UPS found at that place, with when to shut down as
        /// `offered` gives it, the charge and the minutes: the steps in plain words, and last the
        /// command that does the same.
        #[qinvokable]
        #[cxx_name = "setupPlan"]
        fn setup_plan(self: &Monitor, at: i32, when: &QString, charge: i32, minutes: i32) -> QStringList;

        /// Sets NUT up for the UPS found at that place, with when to shut down as above.
        #[qinvokable]
        #[cxx_name = "startSetup"]
        fn start_setup(self: Pin<&mut Monitor>, at: i32, when: &QString, charge: i32, minutes: i32);

        /// Looks for a UPS on the NUT server of another computer and, when there is one, saves
        /// the settings for it, with when to shut down as above.
        #[qinvokable]
        #[cxx_name = "joinServer"]
        fn join_server(self: Pin<&mut Monitor>, host: &QString, when: &QString, charge: i32, minutes: i32);

        /// Takes the guided setup back to its start.
        #[qinvokable]
        #[cxx_name = "resetSetup"]
        fn reset_setup(self: Pin<&mut Monitor>);

        /// Whether NUT of this computer can be repaired: the guided setup kept the files that worked.
        #[qinvokable]
        #[cxx_name = "canRepair"]
        fn can_repair(self: &Monitor) -> bool;

        /// What a repair is going to do, in plain words.
        #[qinvokable]
        #[cxx_name = "repairLines"]
        fn repair_lines(self: &Monitor) -> QStringList;

        /// Puts NUT back as the guided setup last saw it work.
        #[qinvokable]
        #[cxx_name = "startRepair"]
        fn start_repair(self: Pin<&mut Monitor>);

        /// Takes the repair back to its question, unless it is under way.
        #[qinvokable]
        #[cxx_name = "resetRepair"]
        fn reset_repair(self: Pin<&mut Monitor>);

        /// Writes the report for an issue, to be read before it is saved.
        #[qinvokable]
        #[cxx_name = "writeReport"]
        fn write_report(self: Pin<&mut Monitor>);

        /// Saves the report where the user finds it; whether that went well.
        #[qinvokable]
        #[cxx_name = "saveReport"]
        fn save_report(self: Pin<&mut Monitor>) -> bool;

        /// Texts shown one under the other, as a screen reader says them.
        #[qinvokable]
        fn spoken(self: &Monitor, texts: &QStringList) -> QString;

        /// Saves the settings, given as the names `setting` knows and the value of each, as text;
        /// one that is not named stays as it is on disk. The answer is empty, or why saving failed.
        #[qinvokable]
        fn save(self: Pin<&mut Monitor>, names: &QStringList, values: &QStringList) -> QString;
    }

    unsafe extern "RustQt" {
        /// A later start of ups-gui asks the window to come forward, on a page when it names one;
        /// `allowed` is whether the desktop lets it, with the token of a click.
        #[qsignal]
        #[cxx_name = "showRequested"]
        fn show_requested(self: Pin<&mut Monitor>, page: QString, allowed: bool);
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
    setup_offered: bool,
    repair_offered: bool,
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
    shutdown: QString,
    source: QString,
    updated: f64,
    available: QStringList,
    candidates: QStringList,
    auto_model: QString,
    found: QStringList,
    setup_phase: QString,
    setup_step: QString,
    setup_problem: QString,
    repair_phase: QString,
    repair_step: QString,
    repair_problem: QString,
    proof: QString,
    proof_text: QString,
    report: QString,
    report_saved: QString,
    /// The UPSes of `found`.
    devices: Vec<Device>,
    /// Where the trial at the end of the setup is, and the charge this computer shuts down at.
    trial: (Proof, Option<u8>),
    /// When NUT shuts this computer down; None when it does not, or until a reading tells.
    by_nut: Option<NutLimit>,
    /// Whether the upsmon of this computer watches the UPS, by the last reading.
    watched: Option<bool>,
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
        Level::Testing => "testing",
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
            requests.serve(move |page, token| {
                let _ = qt_thread.queue(move |monitor| {
                    if let Some(token) = &token {
                        qobject::use_activation_token(&QString::from(token));
                    }
                    monitor.show_requested(QString::from(&page), token.is_some());
                });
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
            self.as_mut().set_setup_offered(view.guide.setup);
            self.as_mut().set_repair_offered(view.guide.repair);
            self.as_mut().set_phase(QString::from("error"));
            let (proof, limit) = self.rust().trial;
            let there = !self.rust().saved.is_local();
            self.as_mut().show_proof(proof.unheard(there), limit);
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
        self.as_mut().rust_mut().by_nut = view.by_nut;
        self.as_mut().rust_mut().watched = view.watched;
        self.as_mut().set_shutdown(QString::from(&view.shutdown));
        self.as_mut().set_source(QString::from(&view.source));
        self.as_mut().set_updated(now_ms());
        if let Some(available) = &view.available {
            // A name with a tag in it is none NUT gives, and a list of Qt would read it as markup.
            self.as_mut()
                .set_available(list(available.iter().filter(|name| !name.contains('<'))));
        }
        self.as_mut().set_candidates(list(&view.candidates));
        self.as_mut().set_auto_model(QString::from(&view.auto_model));
        self.as_mut().set_phase(QString::from("ok"));
        let (proof, limit) = self.rust().trial;
        self.as_mut().show_proof(proof.next(view.level, view.charge, limit), limit);
    }

    /// Shows where the trial at the end of the setup is.
    fn show_proof(mut self: Pin<&mut Self>, proof: Proof, limit: Option<u8>) {
        self.as_mut().rust_mut().trial = (proof, limit);
        self.as_mut().set_proof(QString::from(proof.name()));
        self.as_mut().set_proof_text(QString::from(proof.text()));
    }

    /// The text of a key of i18n/; the key itself when there is none.
    fn t(&self, key: &QString) -> QString {
        let key = key.to_string();
        QString::from(i18n::text(&key).unwrap_or(&key))
    }

    /// A saved setting as text, as it is on disk: the panel of Plasma may have changed one.
    fn setting(&self, name: &QString) -> QString {
        let saved = &Config::current(&self.rust().saved);
        let text = match name.to_string().as_str() {
            "host" => saved.host.clone(),
            "port" => saved.port.to_string(),
            "ups" => saved.ups.clone(),
            "interval" => saved.interval.clamp(1, 300).to_string(),
            "notify" => saved.notify.to_string(),
            "warn_runtime" => saved.warn_runtime.min(config::MAX_WARN_RUNTIME).to_string(),
            "save_power" => saved.save_power.to_string(),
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
            "by_nut" => shutdown::by_nut(saved, self.rust().watched).to_string(),
            "nut_choice" => shutdown::nut_does_it(self.rust().by_nut),
            "nut_too" => shutdown::nut_does_it_too(self.rust().by_nut),
            "can_ask" => shutdown::can_ask(saved).to_string(),
            "first_start" => config::first_start().to_string(),
            "advanced" => saved.advanced.to_string(),
            _ => String::new(),
        };
        QString::from(&text)
    }

    /// The models of the table whose name has every word given.
    fn search(&self, words: &QString) -> QStringList {
        list(&view::search(&words.to_string()))
    }

    /// Ends the tray icon.
    fn quit_icon(&self) {
        launch::quit_icon();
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
            "issue_page" => report::issue_page(),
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
        let mut cfg = Config::current(&self.rust().saved);
        let mut autostart = config::autostart_enabled();
        for (name, value) in names.iter().zip(values.iter()) {
            let (name, value) = (name.to_string(), value.to_string());
            if name == "autostart" {
                autostart = value == "true";
            } else {
                edit(&mut cfg, &name, value);
            }
        }
        match self.as_mut().adopt(cfg.checked(), autostart) {
            Ok(()) => QString::default(),
            Err(e) => QString::from(&e),
        }
    }

    /// Writes settings to the disk and hands them to the reading thread.
    fn adopt(mut self: Pin<&mut Self>, cfg: Config, autostart: bool) -> Result<(), String> {
        config::store(&cfg, autostart)?;
        let mut rust = self.as_mut().rust_mut();
        if let Some(apply) = &rust.apply {
            let _ = apply.send(cfg.clone());
        }
        rust.saved = cfg;
        Ok(())
    }
}

// ---------------------------
//   Monitor: the report
// ---------------------------
impl qobject::Monitor {
    /// Writes the report, on a thread of its own: the UPS and the system may take seconds.
    fn write_report(mut self: Pin<&mut Self>) {
        self.as_mut().set_report(QString::default());
        self.as_mut().set_report_saved(QString::default());
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let text = report::text();
            let _ = qt_thread.queue(move |monitor| monitor.set_report(QString::from(&text)));
        });
    }

    /// Saves the report as it was read.
    fn save_report(mut self: Pin<&mut Self>) -> bool {
        let saved = report::save(&self.report().to_string());
        let told = match &saved {
            Ok(path) => tf("report.saved", &[&path.display()]),
            Err(e) => tf("report.not_saved", &[e]),
        };
        self.as_mut().set_report_saved(QString::from(&told));
        saved.is_ok()
    }
}

// ---------------------------
//   Monitor: the guided setup
// ---------------------------
impl qobject::Monitor {
    /// Looks for the UPSes plugged in by USB. The list changes only when they do, so that the one
    /// chosen stays chosen.
    fn find_ups(mut self: Pin<&mut Self>) {
        let devices = usb::connected();
        if devices != self.rust().devices {
            let names: Vec<String> = devices.iter().map(|device| device.name.clone()).collect();
            self.as_mut().rust_mut().devices = devices;
            self.as_mut().set_found(list(&names));
        }
    }

    /// The UPS found at a place.
    fn device(&self, at: i32) -> Option<&Device> {
        self.rust().devices.get(usize::try_from(at).ok()?)
    }

    /// When to offer to shut down: the choice, the charge and the time.
    fn offered(&self, at: i32, again: bool) -> QStringList {
        let saved = &Config::current(&self.rust().saved);
        let (device, now) = (self.device(at), self.rust().by_nut);
        let when = When::offered(saved, device, now, again);
        let charge = When::offered_charge(saved, device, now);
        list(&[when.name().to_string(), charge.to_string(), saved.shutdown_time.to_string()])
    }

    /// Whether the charge of a UPS is a guess.
    fn guesses_charge(&self, at: i32) -> bool {
        self.device(at).is_some_and(Device::guesses_charge)
    }

    /// The plan for a UPS and a choice; None when the UPS is no longer there.
    fn plan(&self, at: i32, when: When) -> Option<Plan> {
        Some(Plan {
            device: self.device(at)?.clone(),
            when,
        })
    }

    /// Texts shown one under the other, as a screen reader says them.
    fn spoken(&self, texts: &QStringList) -> QString {
        let texts: Vec<String> = texts.iter().map(QString::to_string).collect();
        QString::from(&i18n::spoken(&texts))
    }

    /// What the setup is going to do, and the command that does the same.
    fn setup_plan(&self, at: i32, when: &QString, charge: i32, minutes: i32) -> QStringList {
        self.plan(at, choice(when, charge, minutes))
            .map_or_else(QStringList::default, |plan| {
                let mut lines = plan.lines();
                lines.push(plan.command());
                list(&lines)
            })
    }

    /// Sets NUT up, on a thread of its own: it takes a minute or more.
    fn start_setup(mut self: Pin<&mut Self>, at: i32, when: &QString, charge: i32, minutes: i32) {
        let Some(plan) = self.plan(at, choice(when, charge, minutes)) else {
            return;
        };
        self.as_mut().set_setup_step(QString::from(t("setup.password")));
        self.as_mut().set_setup_phase(QString::from("working"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let outcome = setup::run(&plan, |step| {
                let step = step.to_string();
                let _ = qt_thread.queue(move |monitor| monitor.set_setup_step(QString::from(&step)));
            });
            let _ = qt_thread.queue(move |monitor| {
                let cfg = setup::settings_here(&Config::current(&monitor.rust().saved), &plan, &outcome);
                monitor.end_setup(cfg, plan.when, &outcome);
            });
        });
    }

    /// Looks for a UPS on another computer, on a thread of its own: the network may be slow.
    fn join_server(mut self: Pin<&mut Self>, host: &QString, when: &QString, charge: i32, minutes: i32) {
        let (host, when) = (host.to_string(), choice(when, charge, minutes));
        self.as_mut().set_setup_step(QString::from(t("setup.looking")));
        self.as_mut().set_setup_phase(QString::from("working"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let problem = setup::look(&host, setup::UPSD_PORT);
            let _ = qt_thread.queue(move |monitor| {
                let saved = Config::current(&monitor.rust().saved);
                let cfg = setup::settings_there(&saved, &host, setup::UPSD_PORT, when);
                let ups = if problem.is_empty() { host } else { String::new() };
                monitor.end_setup(cfg, when, &Outcome { ups, problem });
            });
        });
    }

    /// The end of the setup: with a UPS that answers, the settings for it are saved, and the icon
    /// is there from the next login on.
    fn end_setup(mut self: Pin<&mut Self>, cfg: Config, when: When, outcome: &Outcome) {
        let (mut phase, mut problem) = match (outcome.ups.is_empty(), outcome.problem.is_empty()) {
            (true, _) => ("failed", outcome.problem.clone()),
            (false, true) => ("done", String::new()),
            (false, false) => ("partly", setup::partly_note(when, &outcome.problem)),
        };
        if phase != "failed" {
            self.as_mut().show_proof(Proof::default(), setup::charge_after(&cfg, when));
            if let Err(e) = self.as_mut().adopt(cfg, true) {
                (phase, problem) = ("failed", e);
            }
        }
        self.as_mut().set_setup_problem(QString::from(&problem));
        self.as_mut().set_setup_phase(QString::from(phase));
    }

    /// Takes the setup back to its start.
    fn reset_setup(mut self: Pin<&mut Self>) {
        if *self.setup_phase() == QString::from("working") {
            // Left and opened again: it goes on, and its page shows how far it is.
            return;
        }
        self.as_mut().set_setup_problem(QString::default());
        self.as_mut().set_setup_phase(QString::default());
    }

    /// Whether NUT of this computer can be repaired.
    fn can_repair(&self) -> bool {
        self.rust().saved.is_local() && setup::can_repair()
    }

    /// What a repair is going to do.
    fn repair_lines(&self) -> QStringList {
        list(&setup::repair_lines())
    }

    /// Repairs NUT, on a thread of its own: the UPS is waited for.
    fn start_repair(mut self: Pin<&mut Self>) {
        if *self.repair_phase() == QString::from("working") {
            return;
        }
        self.as_mut().set_repair_problem(QString::default());
        self.as_mut().set_repair_step(QString::from(t("setup.password")));
        self.as_mut().set_repair_phase(QString::from("working"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let outcome = setup::repair(|step| {
                let step = step.to_string();
                let _ = qt_thread.queue(move |monitor| monitor.set_repair_step(QString::from(&step)));
            });
            let _ = qt_thread.queue(move |mut monitor| {
                let phase = if outcome.problem.is_empty() { "done" } else { "failed" };
                monitor.as_mut().set_repair_problem(QString::from(&outcome.problem));
                monitor.as_mut().set_repair_phase(QString::from(phase));
                // What is behind the dialog is read again now, and not at its next turn.
                let rust = monitor.rust();
                if let Some(apply) = &rust.apply {
                    let _ = apply.send(Config::current(&rust.saved));
                }
            });
        });
    }

    /// Takes the repair back to its question.
    fn reset_repair(mut self: Pin<&mut Self>) {
        if *self.repair_phase() != QString::from("working") {
            self.as_mut().set_repair_problem(QString::default());
            self.as_mut().set_repair_phase(QString::default());
        }
    }
}

/// When to shut down, as the interface gives it: its boxes keep the numbers in their range.
fn choice(when: &QString, charge: i32, minutes: i32) -> When {
    let charge = u8::try_from(charge).unwrap_or(SHUTDOWN_CHARGES.0);
    let minutes = u32::try_from(minutes).unwrap_or(SHUTDOWN_TIMES.0);
    When::named(&when.to_string(), charge, minutes).unwrap_or(When::Charge(charge))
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
        "save_power" => cfg.save_power = flag,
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

#[cfg(test)]
mod tests {
    /// The window.
    const WINDOW: &str = include_str!("../qml/Main.qml");

    #[test]
    fn no_text_of_the_window_is_read_as_markup() {
        // What the server sends is among them. Each of these takes a tag for markup unless it is told
        // not to: only the components that tell it are made of them.
        for made_of in ["QQC2.Label {", "Kirigami.Heading {", "Kirigami.SelectableLabel {"] {
            let mut found = 0;
            for (at, _) in WINDOW.match_indices(made_of) {
                let line = WINDOW[..at].rsplit('\n').next().unwrap_or_default();
                assert!(line.trim_start().starts_with("component "), "{line}{made_of}");
                let body = WINDOW[at..].split("\n    }").next().unwrap_or_default();
                assert!(body.contains(".PlainText"), "{line}{made_of}");
                found += 1;
            }
            assert_eq!(found, 1, "{made_of}");
        }
    }
}
