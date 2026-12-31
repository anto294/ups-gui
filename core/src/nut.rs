//! A read-only client for upsd (Network UPS Tools): its text protocol over TCP.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::config::is_this_computer;
use crate::i18n::{t, tf};

/// How long a connection to upsd may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);

/// How long upsd may take to answer, or to take a command.
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one whole query may take, however slowly upsd answers.
const QUERY_TIMEOUT: Duration = Duration::from_secs(20);

/// The longest line taken from upsd: far above any variable NUT has.
const MAX_LINE: u64 = 64 * 1024;

/// The most rows one list may have.
const MAX_ROWS: usize = 4096;

/// The drivers of the UPSes that speak the Megatec protocol and its kin, which report no charge:
/// the driver guesses it from the voltage of the battery.
const GUESSING_DRIVERS: [&str; 3] = ["nutdrv_qx", "blazer_usb", "blazer_ser"];

/// The charge, in percent, from which a battery on mains power is not taken as charging by itself:
/// a full one is let down a little before the UPS charges it again.
const TOPPED_UP: f64 = 95.0;

/// The flags of ups.status and the text of each, in the order they are shown.
const STATUS_TEXTS: &[(&str, &str)] = &[
    ("OL", "status.ol"),
    ("OB", "status.ob"),
    ("LB", "status.lb"),
    ("HB", "status.hb"),
    ("CHRG", "status.chrg"),
    ("RB", "status.rb"),
    ("BYPASS", "status.bypass"),
    ("CAL", "status.cal"),
    ("OFF", "status.off"),
    ("OVER", "status.over"),
    ("TRIM", "status.trim"),
    ("BOOST", "status.boost"),
    ("FSD", "status.fsd"),
];

// ---------------------------
//   Level
// ---------------------------
/// What the power is doing, as far as the icon and the notifications care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// A state with none of the flags below: the UPS answers, and what it does is not clear.
    Unknown,
    /// In bypass, or with its output off: the UPS would not carry the devices through a blackout.
    Unprotected,
    /// On mains power.
    Online,
    /// On battery.
    OnBattery,
    /// On battery and almost empty, or shutting down.
    LowBattery,
    /// On battery on purpose, with the power there: the UPS calibrates itself.
    Testing,
}

// ---------------------------
//   UpsData
// ---------------------------
/// One full reading of the variables of a UPS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpsData {
    /// The name upsd knows the UPS by.
    pub name: String,
    /// Its variables: "battery.charge" and the like.
    pub vars: BTreeMap<String, String>,
    /// The variables the UPS did not report: added from the models table, or computed (db.rs).
    pub estimated: BTreeSet<String>,
    /// The model the models table knows this UPS as, when it knows it.
    pub database: Option<String>,
    /// Whether the upsmon of this computer is logged in to it, as it is while it watches it: one that runs
    /// may watch another UPS, or have been refused. None where upsd does not tell.
    pub watched: Option<bool>,
}

// ---------------------------
//   Reading
// ---------------------------
/// What one query of upsd gives.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The UPS asked for.
    pub data: UpsData,
    /// Every UPS upsd lists.
    pub available: Vec<String>,
}

// ---------------------------
//   UpsData impl
// ---------------------------
impl UpsData {
    /// Adds a variable the UPS did not report, and remembers that it did not.
    pub fn add(&mut self, key: &str, value: String) {
        self.vars.insert(key.to_string(), value);
        self.estimated.insert(key.to_string());
    }

    /// Whether a variable was added here, not reported by the UPS.
    pub fn is_estimated(&self, key: &str) -> bool {
        self.estimated.contains(key)
    }

    /// Marks what the driver worked out by itself, which the UPS did not measure. A driver told
    /// two runtimes of the model (runtimecal in ups.conf) counts the charge and the runtime down
    /// by the clock; the drivers of the Megatec family otherwise guess the charge from the voltage
    /// of the battery, between the two limits they publish.
    fn mark_driver_estimates(&mut self) {
        let has = |key: &str| self.vars.contains_key(key);
        let by_clock = has("driver.parameter.runtimecal");
        let by_voltage = self.get("driver.name").is_some_and(|name| GUESSING_DRIVERS.contains(&name))
            && has("battery.voltage.low")
            && has("battery.voltage.high");
        let guessed: &[&str] = match (by_clock, by_voltage) {
            (true, _) => &["battery.charge", "battery.runtime"],
            (false, true) => &["battery.charge"],
            (false, false) => &[],
        };
        for key in guessed {
            if has(key) {
                self.estimated.insert((*key).to_string());
            }
        }
    }

    /// A variable as upsd gives it.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars.get(key).map(String::as_str)
    }

    /// A variable as a number; None when it is missing or not one: "nan" and "inf", which read as
    /// numbers too, are none a UPS can mean.
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.trim().parse().ok().filter(|number: &f64| number.is_finite())
    }

    /// Whether ups.status has a flag ("OL", "OB"…).
    pub fn has_flag(&self, flag: &str) -> bool {
        self.get("ups.status")
            .is_some_and(|s| s.split_whitespace().any(|f| f == flag))
    }

    /// What the power is doing.
    pub fn level(&self) -> Level {
        if self.has_flag("OB") && self.has_flag("CAL") && !self.has_flag("FSD") {
            return Level::Testing;
        }
        // With the power back both may stand for long: the battery is below its limit until it is
        // charged again, and upsd keeps the order until it is started again.
        if (self.has_flag("LB") || self.has_flag("FSD")) && !self.has_flag("OL") {
            Level::LowBattery
        } else if self.has_flag("OB") {
            Level::OnBattery
        } else if self.has_flag("BYPASS") || self.has_flag("OFF") {
            // Before OL: an on-line UPS in bypass says "OL BYPASS", and protects nothing.
            Level::Unprotected
        } else if self.has_flag("OL") {
            Level::Online
        } else {
            Level::Unknown
        }
    }

    /// Whether the battery is charging. Many UPSes never say it, those of the Megatec family among
    /// them: on mains power, a battery below [`TOPPED_UP`] is taken as charging.
    pub fn is_charging(&self) -> bool {
        self.has_flag("CHRG")
            || (self.level() == Level::Online
                && !self.has_flag("DISCHRG")
                && self.number("battery.charge").is_some_and(|charge| charge < TOPPED_UP))
    }

    /// The state in words: "On line, charging". A state with no known flag is shown as upsd gives it.
    pub fn status_text(&self) -> String {
        let parts: Vec<&str> = STATUS_TEXTS
            .iter()
            .filter(|(flag, _)| self.has_flag(flag) || (*flag == "CHRG" && self.is_charging()))
            .map(|(_, key)| t(key))
            .collect();
        if parts.is_empty() {
            return match self.get("ups.status") {
                Some(s) if !s.trim().is_empty() => s.to_string(),
                _ => t("status.unknown").to_string(),
            };
        }
        let joined = parts.join(", ");
        let mut chars = joined.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => joined,
        }
    }

    /// The runtime left, in seconds; None when there is none to give.
    pub fn runtime_secs(&self) -> Option<u64> {
        let secs = self.number("battery.runtime")?;
        (secs >= 0.0).then(|| secs.round() as u64)
    }

    /// The runtime left, "12 min"; None when there is none to give. One the UPS did not report,
    /// estimated from its model, is marked: "≈ 12 min".
    pub fn runtime_text(&self) -> Option<String> {
        let text = duration_text(self.runtime_secs()?);
        Some(if self.is_estimated("battery.runtime") {
            format!("≈ {text}")
        } else {
            text
        })
    }

    /// The charge, "87 %"; one the driver guessed is marked: "≈ 87 %". None when there is none.
    pub fn charge_text(&self) -> Option<String> {
        let charge = self.charge_percent()?;
        Some(if self.is_estimated("battery.charge") {
            format!("≈ {charge} %")
        } else {
            format!("{charge} %")
        })
    }

    /// The load, "23 %", with the power it draws when that is known: "23 % · ≈ 152 VA".
    pub fn load_text(&self) -> Option<String> {
        let load = self.number("ups.load")?;
        Some(match self.load_power_text() {
            Some(power) => format!("{load:.0} % · {power}"),
            None => format!("{load:.0} %"),
        })
    }

    /// The power the load draws: the one the UPS reports, "152 W", or the load's share of the
    /// nominal power, "≈ 152 VA". None when neither can be told.
    pub fn load_power_text(&self) -> Option<String> {
        if let Some(w) = self.number("ups.realpower") {
            return Some(format!("{w:.0} W"));
        }
        let load = self.number("ups.load")?;
        let (nominal, unit) = self
            .number("ups.realpower.nominal")
            .map(|w| (w, "W"))
            .or_else(|| self.number("ups.power.nominal").map(|va| (va, "VA")))?;
        Some(format!("≈ {:.0} {unit}", load / 100.0 * nominal))
    }

    /// The estimated time to a full charge, "2 h 10 min": the share of the charge that is missing,
    /// over the time of a full recharge the driver was told (chargetime in ups.conf). None on
    /// battery, at a full charge, or when either value is missing.
    pub fn charge_time_text(&self) -> Option<String> {
        if !self.has_flag("OL") || self.has_flag("OB") {
            return None;
        }
        let charge = self.number("battery.charge")?;
        let full = self.number("driver.parameter.chargetime")?;
        if !(0.0..100.0).contains(&charge) || full <= 0.0 {
            return None;
        }
        Some(duration_text(((100.0 - charge) / 100.0 * full).round() as u64))
    }

    /// The state in plain words, for the easy interface: a title and a sentence that says what
    /// it means. A state with none of the flags known keeps the words upsd has for it.
    pub fn plain_state(&self) -> (String, String) {
        let (title, note) = match self.level() {
            Level::Online if self.is_charging() => (t("easy.online"), t("easy.online_charging_note")),
            Level::Online => (t("easy.online"), t("easy.online_note")),
            Level::OnBattery => (t("easy.battery"), t("easy.battery_note")),
            Level::LowBattery => (t("easy.low"), t("easy.low_note")),
            Level::Testing => (t("easy.testing"), t("easy.testing_note")),
            Level::Unprotected if self.has_flag("BYPASS") => (t("easy.unprotected"), t("easy.bypass_note")),
            Level::Unprotected => (t("easy.unprotected"), t("easy.off_note")),
            Level::Unknown => return (t("easy.unknown").to_string(), self.status_text()),
        };
        (title.to_string(), note.to_string())
    }

    /// The lines of the icon's panel, for the values the UPS gives: all of them in the advanced
    /// interface, the charge and the time on battery in the easy one.
    pub fn detail_lines(&self, advanced: bool) -> Vec<String> {
        self.details(advanced)
            .into_iter()
            .map(|(label, text)| format!("{label}: {text}"))
            .collect()
    }

    /// The values of [`Self::detail_lines`], each with its name apart: "Charge" and "87 %".
    pub fn details(&self, advanced: bool) -> Vec<(String, String)> {
        let named = |label: &'static str, text: Option<String>| text.map(|text| (t(label).to_string(), text));
        if !advanced {
            return [
                named("easy.charge", self.charge_text()),
                named("easy.runtime", self.runtime_text()),
            ]
            .into_iter()
            .flatten()
            .collect();
        }
        let number = |key: &str, unit: &str| self.number(key).map(|v| format!("{v:.1} {unit}"));
        [
            named("value.charge", self.charge_text()),
            named("value.runtime", self.runtime_text()),
            named("value.recharge", self.charge_time_text()),
            named(
                "value.load",
                self.number("ups.load").map(|v| match self.load_power_text() {
                    Some(power) => format!("{v:.0} % ({power})"),
                    None => format!("{v:.0} %"),
                }),
            ),
            named("value.input", number("input.voltage", "V")),
            named("value.output", number("output.voltage", "V")),
            named("value.battery", number("battery.voltage", "V")),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The maker and the model; the name upsd knows the UPS by when it gives neither.
    pub fn model(&self) -> String {
        let pick = |a: &str, b: &str| self.get(a).or(self.get(b)).unwrap_or("").trim().to_string();
        let full = format!("{} {}", pick("device.mfr", "ups.mfr"), pick("device.model", "ups.model"));
        let full = full.trim();
        if full.is_empty() {
            self.name.clone()
        } else {
            full.to_string()
        }
    }

    /// The charge as a whole percentage.
    pub fn charge_percent(&self) -> Option<u8> {
        self.number("battery.charge").map(|c| c.round().clamp(0.0, 100.0) as u8)
    }

    /// One line for the tooltip and the notifications: state, charge, runtime.
    pub fn summary(&self) -> String {
        let mut parts = vec![self.status_text()];
        if let Some(c) = self.charge_percent() {
            let about = if self.is_estimated("battery.charge") { "≈ " } else { "" };
            parts.push(format!("{about}{c}%"));
        }
        if let Some(rt) = self.runtime_text() {
            parts.push(rt);
        }
        parts.join(" · ")
    }
}

// ---------------------------
//   upsmon
// ---------------------------
/// The program of NUT that shuts a computer down when the battery of its UPS runs out.
const UPSMON: &str = "upsmon";

/// Whether upsmon runs on this computer. Without it nothing shuts the computer down in time,
/// unless ups-gui is told to (shutdown.rs), whatever upsd, here or on a server, knows of the UPS.
pub fn upsmon_running() -> bool {
    process_running(UPSMON)
}

/// The server of NUT.
const UPSD: &str = "upsd";

/// Where a distribution puts upsd, besides the folders of PATH, which often leaves these out
/// for a user.
const SERVER_DIRS: [&str; 4] = ["/usr/sbin", "/sbin", "/usr/local/sbin", "/usr/bin"];

/// The folders NUT keeps its settings in, by distribution: the second is that of the ones below.
const CONF_DIRS: [&str; 2] = ["/etc/nut", "/etc/ups"];

/// The distributions whose NUT keeps its settings in the second, as they and those made from them name
/// themselves in os-release.
const SECOND_DIR: [&str; 3] = ["fedora", "rhel", "suse"];

/// Whether upsd runs on this computer.
pub fn upsd_running() -> bool {
    process_running(UPSD)
}

/// Whether upsd is installed on this computer, as far as its usual folders tell.
pub fn upsd_installed() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(SERVER_DIRS.iter().map(std::path::PathBuf::from))
        .any(|dir| dir.join(UPSD).is_file())
}

/// The folder of the settings of NUT on this computer; where NUT is not there yet, the one it will have.
pub fn conf_dir() -> &'static str {
    CONF_DIRS
        .into_iter()
        .find(|dir| std::path::Path::new(dir).is_dir())
        .unwrap_or_else(|| conf_dir_of(&std::fs::read_to_string("/etc/os-release").unwrap_or_default()))
}

/// The folder of the settings of NUT on a distribution, by what its os-release says.
fn conf_dir_of(os_release: &str) -> &'static str {
    let second = os_release
        .lines()
        .filter_map(|line| line.strip_prefix("ID=").or_else(|| line.strip_prefix("ID_LIKE=")))
        .flat_map(|names| names.trim_matches('"').split_whitespace())
        .any(|name| SECOND_DIR.contains(&name));
    CONF_DIRS[usize::from(second)]
}

/// Whether a process of that name runs, by the names /proc gives.
fn process_running(name: &str) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .any(|entry| std::fs::read_to_string(entry.path().join("comm")).is_ok_and(|comm| comm.trim_end() == name))
}

// ---------------------------
//   duration_text
// ---------------------------
/// A duration in words: "1 h 05 min", "12 min", "40 s".
pub(crate) fn duration_text(total: u64) -> String {
    let (h, m) = (total / 3600, (total % 3600) / 60);
    if h > 0 {
        tf("time.hours", &[&h, &format!("{m:02}")])
    } else if m > 0 {
        tf("time.minutes", &[&m])
    } else {
        tf("time.seconds", &[&total])
    }
}

// ---------------------------
//   Cause
// ---------------------------
/// What a reading failed for, as far as it tells what to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// No connection to upsd: it does not run, or not there, or the network does not reach it.
    NoServer,
    /// upsd answers and has no UPS.
    NoUps,
    /// upsd has no UPS of the name asked for; these are the ones it has.
    NotFound(Vec<String>),
    /// The driver of the UPS does not talk to upsd, or its data are stale.
    Driver,
    /// upsd refuses this computer.
    Denied,
    /// Anything else: an answer cut short, too long, or not one of upsd.
    Other,
}

// ---------------------------
//   Failure
// ---------------------------
/// A reading that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// What it failed for.
    pub cause: Cause,
    /// The failure in words for the user, in the language of the session.
    pub text: String,
}

// ---------------------------
//   Failure impl
// ---------------------------
impl Failure {
    /// A failure of that cause, in those words.
    fn new(cause: Cause, text: String) -> Self {
        Self { cause, text }
    }
}

// ---------------------------
//   fetch
// ---------------------------
/// Queries upsd for a UPS; an empty `ups` asks for the first one it lists.
pub fn fetch(host: &str, port: u16, ups: &str) -> Result<Reading, Failure> {
    let host = if host.trim().is_empty() { "localhost" } else { host.trim() };
    let stream = connect(host, port).map_err(|text| Failure::new(Cause::NoServer, text))?;
    let io_err = |e: io::Error| Failure::new(Cause::Other, tf("error.io", &[&host, &port, &e]));
    stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(io_err)?;
    stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(io_err)?;
    let mut writer = stream.try_clone().map_err(io_err)?;
    query(&mut BufReader::new(stream), &mut writer, host, ups)
}

// ---------------------------
//   query
// ---------------------------
/// The conversation of a reading, over a connection already made. It is apart from the network for
/// the fuzz target (fuzz/), which answers in the place of a server.
pub fn query(reader: &mut impl BufRead, writer: &mut impl Write, host: &str, ups: &str) -> Result<Reading, Failure> {
    let deadline = Instant::now() + QUERY_TIMEOUT;

    let available: Vec<String> = list(reader, writer, "LIST UPS", deadline)
        .map_err(|e| describe(&e, host, ups))?
        .into_iter()
        .filter(|row| row.len() >= 2 && row[0] == "UPS")
        .map(|row| row[1].clone())
        .collect();

    let ups = ups.trim();
    let name = if ups.is_empty() {
        available
            .first()
            .cloned()
            .ok_or_else(|| Failure::new(Cause::NoUps, tf("error.no_ups", &[&host])))?
    } else if available.iter().any(|a| a == ups) {
        ups.to_string()
    } else {
        let text = tf("error.not_found", &[&ups, &host, &available.join(", ")]);
        return Err(Failure::new(Cause::NotFound(available), text));
    };

    let vars = list(reader, writer, &format!("LIST VAR {name}"), deadline)
        .map_err(|e| describe(&e, host, &name))?
        .into_iter()
        .filter(|row| row.len() >= 4 && row[0] == "VAR")
        .map(|row| (row[2].clone(), row[3].clone()))
        .collect();

    // Of the NUT of this computer alone: that of another one may be of any kind, and slow to refuse.
    let watched = is_this_computer(host)
        .then(|| list(reader, writer, &format!("LIST CLIENT {name}"), deadline).ok())
        .flatten()
        .map(|rows| rows.iter().any(|row| row.len() >= 3 && row[0] == "CLIENT" && is_own(&row[2])));

    let _ = writer.write_all(b"LOGOUT\n");
    let mut data = UpsData {
        name,
        vars,
        watched,
        ..Default::default()
    };
    data.mark_driver_estimates();
    Ok(Reading { data, available })
}

/// Whether an address is of this computer: only one of its own can be listened on.
fn is_own(address: &str) -> bool {
    address
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.to_canonical().is_loopback() || UdpSocket::bind((ip, 0)).is_ok())
}

// ---------------------------
//   connect
// ---------------------------
/// Opens the connection, trying each address the name resolves to.
fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let addrs = (host, port).to_socket_addrs().map_err(|_| tf("error.resolve", &[&host]))?;
    let mut last = t("error.no_address").to_string();
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => return Ok(s),
            Err(e) => last = network_text(&e),
        }
    }
    Err(tf("error.connect", &[&host, &port, &last]))
}

/// Why the network failed, in words for the user: those of the system, "Connection refused (os error
/// 111)", say nothing to most, and stay only for what seldom happens.
fn network_text(error: &io::Error) -> String {
    let key = match error.kind() {
        ErrorKind::ConnectionRefused => "error.refused",
        // A read that waits for its time to be up ends as one that would have to wait.
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "error.slow",
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => "error.unreachable",
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => "error.cut",
        _ => return error.to_string(),
    };
    t(key).to_string()
}

// ---------------------------
//   ListError
// ---------------------------
/// Why a LIST command gave no rows.
enum ListError {
    /// The connection failed.
    Io(io::Error),
    /// upsd closed the connection before the end of the list.
    Closed,
    /// upsd answered ERR with this code.
    Upsd(String),
    /// A line or a list longer than upsd has any reason to send.
    TooLong,
}

// ---------------------------
//   list
// ---------------------------
/// Sends a LIST command and gives its rows, already split into words, up to END. The answer is
/// bounded in time and in size: the server may be any computer on the network. Bytes that are
/// not UTF-8, which some devices put in their names, are replaced and do not fail the reading.
fn list(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    command: &str,
    deadline: Instant,
) -> Result<Vec<Vec<String>>, ListError> {
    writer.write_all(format!("{command}\n").as_bytes()).map_err(ListError::Io)?;
    let mut rows = Vec::new();
    loop {
        if Instant::now() > deadline {
            return Err(ListError::Io(ErrorKind::TimedOut.into()));
        }
        let mut raw = Vec::new();
        let read = reader
            .by_ref()
            .take(MAX_LINE)
            .read_until(b'\n', &mut raw)
            .map_err(ListError::Io)?;
        if read == 0 {
            return Err(ListError::Closed);
        }
        if raw.last() != Some(&b'\n') && read as u64 >= MAX_LINE {
            return Err(ListError::TooLong);
        }
        let tokens = tokenize(&String::from_utf8_lossy(&raw));
        match tokens.first().map(String::as_str) {
            None | Some("BEGIN") => {}
            Some("END") => return Ok(rows),
            Some("ERR") => return Err(ListError::Upsd(tokens.get(1).cloned().unwrap_or_default())),
            Some(_) if rows.len() >= MAX_ROWS => return Err(ListError::TooLong),
            Some(_) => rows.push(tokens),
        }
    }
}

// ---------------------------
//   describe
// ---------------------------
/// A failed LIST as a failure of the reading: its cause, and words for the user.
fn describe(err: &ListError, host: &str, ups: &str) -> Failure {
    let (cause, text) = match err {
        ListError::Io(e) => (Cause::Other, tf("error.no_answer", &[&host, &network_text(e)])),
        ListError::Closed => (Cause::Other, tf("error.closed", &[&host])),
        ListError::TooLong => (Cause::Other, tf("error.too_long", &[&host])),
        ListError::Upsd(code) => match code.as_str() {
            "DATA-STALE" => (Cause::Driver, t("error.stale").to_string()),
            "DRIVER-NOT-CONNECTED" => (Cause::Driver, t("error.driver").to_string()),
            "UNKNOWN-UPS" => (Cause::NotFound(Vec::new()), tf("error.unknown_ups", &[&ups])),
            "ACCESS-DENIED" => (Cause::Denied, tf("error.denied", &[&host])),
            other => (Cause::Other, tf("error.upsd", &[&other])),
        },
    };
    Failure::new(cause, text)
}

// ---------------------------
//   tokenize
// ---------------------------
/// Splits a line of the protocol into words, honouring "quotes" and backslash escapes.
fn tokenize(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut have_token = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                    have_token = true;
                }
            }
            '"' => {
                in_quotes = !in_quotes;
                have_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if have_token {
                    out.push(std::mem::take(&mut cur));
                }
                have_token = false;
            }
            c => {
                cur.push(c);
                have_token = true;
            }
        }
    }
    if have_token {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deadline far enough for a test.
    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    #[test]
    fn the_folder_of_nut_is_that_of_the_distribution() {
        let of = |ids: &str| conf_dir_of(&format!("NAME=\"A system\"\n{ids}\nVERSION_ID=1\n"));
        for ids in [
            "ID=debian",
            "ID=ubuntu\nID_LIKE=debian",
            "ID=linuxmint\nID_LIKE=\"ubuntu debian\"",
            "ID=arch",
            "",
        ] {
            assert_eq!(of(ids), "/etc/nut", "{ids}");
        }
        for ids in [
            "ID=fedora",
            "ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\"",
            "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"",
            "ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"",
        ] {
            assert_eq!(of(ids), "/etc/ups", "{ids}");
        }
    }

    #[test]
    fn a_reading_is_a_conversation_that_needs_no_network() {
        let answers = "BEGIN LIST UPS\nUPS one \"The first\"\nEND LIST UPS\n\
                       BEGIN LIST VAR one\nVAR one ups.status \"OB LB\"\nEND LIST VAR one\n";
        let mut asked = Vec::new();
        let reading = query(&mut answers.as_bytes(), &mut asked, "host", "").expect("a reading");
        assert_eq!(reading.available, ["one"]);
        assert_eq!(reading.data.get("ups.status"), Some("OB LB"));
        assert_eq!(asked, b"LIST UPS\nLIST VAR one\nLOGOUT\n");
    }

    #[test]
    fn a_value_that_is_no_number_is_not_given() {
        let mut data = UpsData::default();
        for (text, charge) in [("nan", None), ("-inf", None), ("", None), ("n/a", None), (" 87.4 ", Some(87))] {
            data.vars.insert("battery.charge".into(), text.into());
            assert_eq!(data.charge_percent(), charge, "{text}");
        }
    }

    #[test]
    fn a_failure_of_the_network_is_told_in_plain_words() {
        // Nothing listens on a port that was just let go.
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap();
        let refused = fetch("127.0.0.1", free.port(), "").unwrap_err();
        assert_eq!(refused.cause, Cause::NoServer);
        assert!(refused.text.ends_with("no NUT server answers there"), "{}", refused.text);
        let unknown = fetch("no such computer", 3493, "").unwrap_err();
        assert_eq!(unknown.text, "The network knows no computer named no such computer");
        // What the system says when the time to wait for an answer is up.
        assert_eq!(network_text(&io::Error::from_raw_os_error(11)), t("error.slow"));
        assert_eq!(network_text(&io::Error::from_raw_os_error(113)), t("error.unreachable"));
        assert_eq!(network_text(&io::Error::from_raw_os_error(104)), t("error.cut"));
        assert!(network_text(&io::Error::from_raw_os_error(24)).contains("open files"));
    }

    #[test]
    fn tokenize_handles_quotes_and_escapes() {
        assert_eq!(
            tokenize("VAR ups device.model \"Back-UPS \\\"Pro\\\" 900\"\n"),
            vec!["VAR", "ups", "device.model", "Back-UPS \"Pro\" 900"]
        );
        assert_eq!(tokenize("VAR ups ups.test.result \"\"\n").len(), 4);
        assert_eq!(tokenize("  \n").len(), 0);
    }

    #[test]
    fn list_reads_until_end_and_reports_errors() {
        let mut out = Vec::new();
        let mut input: &[u8] = b"BEGIN LIST VAR u\nVAR u ups.status \"OB LB\"\nVAR u battery.charge \"12\"\nEND LIST VAR u\n";
        let rows = list(&mut input, &mut out, "LIST VAR u", soon()).ok().unwrap();
        assert_eq!(out, b"LIST VAR u\n");
        assert_eq!(rows.len(), 2);

        let mut input: &[u8] = b"ERR DATA-STALE\n";
        assert!(matches!(
            list(&mut input, &mut Vec::new(), "LIST VAR u", soon()),
            Err(ListError::Upsd(code)) if code == "DATA-STALE"
        ));
    }

    #[test]
    fn list_is_bounded_and_takes_bytes_that_are_not_utf8() {
        // A Latin-1 byte in a name does not fail the reading.
        let mut input: &[u8] = b"VAR u ups.model \"Sm\xe5rt\"\nEND LIST VAR u\n";
        let rows = list(&mut input, &mut Vec::new(), "LIST VAR u", soon()).ok().unwrap();
        assert_eq!(rows[0][3], "Sm\u{fffd}rt");

        // A line with no end, a list with no end, an answer that takes too long.
        let endless = vec![b'x'; usize::try_from(MAX_LINE).unwrap() + 10];
        assert!(matches!(
            list(&mut endless.as_slice(), &mut Vec::new(), "LIST UPS", soon()),
            Err(ListError::TooLong)
        ));
        let many = "VAR u a b\n".repeat(MAX_ROWS + 1);
        assert!(matches!(
            list(&mut many.as_bytes(), &mut Vec::new(), "LIST UPS", soon()),
            Err(ListError::TooLong)
        ));
        let mut input: &[u8] = b"VAR u a b\n";
        let past = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert!(matches!(
            list(&mut input, &mut Vec::new(), "LIST UPS", past),
            Err(ListError::Io(_))
        ));
    }

    #[test]
    fn status_helpers() {
        let mut d = UpsData {
            name: "u".into(),
            ..Default::default()
        };
        d.vars.insert("ups.status".into(), "OL CHRG".into());
        d.vars.insert("battery.charge".into(), "87".into());
        d.vars.insert("battery.runtime".into(), "3900".into());
        assert_eq!(d.level(), Level::Online);
        assert_eq!(d.summary(), "On line, charging · 87% · 1 h 05 min");
        for back in ["OL CHRG LB", "FSD OL CHRG"] {
            d.vars.insert("ups.status".into(), back.into());
            assert_eq!(d.level(), Level::Online, "{back}");
        }
        d.vars.insert("ups.status".into(), "OB LB".into());
        assert_eq!(d.level(), Level::LowBattery);
        assert_eq!(d.model(), "u");
        // A calibration runs the battery down with the power there; an order to shut down is one all the same.
        d.vars.insert("ups.status".into(), "OB CAL LB".into());
        assert_eq!(d.level(), Level::Testing);
        assert_eq!(d.plain_state().0, "The UPS is testing its battery");
        d.vars.insert("ups.status".into(), "FSD OB CAL LB".into());
        assert_eq!(d.level(), Level::LowBattery);
    }

    #[test]
    fn a_ups_that_never_says_it_charges_is_seen_charging() {
        let charging = |status: &str, charge: &str| {
            let mut d = UpsData::default();
            d.vars.insert("ups.status".into(), status.into());
            d.vars.insert("battery.charge".into(), charge.into());
            (d.is_charging(), d.status_text())
        };
        assert_eq!(charging("OL", "73"), (true, "On line, charging".to_string()));
        // A full battery is let down a little before it is charged again, unless the UPS says so.
        assert_eq!(charging("OL", "97"), (false, "On line".to_string()));
        assert!(charging("OL CHRG", "97").0);
        // Not on battery, not while the UPS says the opposite, not without a charge to go by.
        for (status, charge) in [("OB", "73"), ("OL DISCHRG", "73"), ("OL BYPASS", "73"), ("OL", "")] {
            assert!(!charging(status, charge).0, "{status} {charge}");
        }
    }

    #[test]
    fn a_running_process_is_found_by_its_name() {
        let me = std::fs::read_to_string("/proc/self/comm").unwrap();
        assert!(process_running(me.trim_end()));
        assert!(!process_running("no-such-program-of-ups-gui"));
    }

    #[test]
    fn what_the_driver_guesses_is_marked() {
        // A driver of the Megatec family guesses the charge from the voltage.
        let mut d = UpsData::default();
        for (key, value) in [
            ("driver.name", "nutdrv_qx"),
            ("battery.voltage.low", "20.8"),
            ("battery.voltage.high", "26.0"),
            ("battery.charge", "100"),
            ("battery.runtime", "1800"),
        ] {
            d.vars.insert(key.into(), value.into());
        }
        d.mark_driver_estimates();
        assert_eq!(d.charge_text().as_deref(), Some("≈ 100 %"));
        assert_eq!(d.runtime_text().as_deref(), Some("30 min"));
        // Told two runtimes of the model, a driver counts both down by the clock.
        d.vars.insert("driver.parameter.runtimecal".into(), "210,100,600,50".into());
        d.mark_driver_estimates();
        assert_eq!(d.runtime_text().as_deref(), Some("≈ 30 min"));
        d.vars.insert("ups.status".into(), "OB".into());
        assert_eq!(d.summary(), "On battery · ≈ 100% · ≈ 30 min");
        // A UPS that measures its charge is taken at its word.
        let mut d = UpsData::default();
        d.vars.insert("driver.name".into(), "usbhid-ups".into());
        d.vars.insert("battery.charge".into(), "87".into());
        d.mark_driver_estimates();
        assert_eq!(d.charge_text().as_deref(), Some("87 %"));
    }

    #[test]
    fn charge_time_and_panel_lines() {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), "OL CHRG".into());
        d.vars.insert("battery.charge".into(), "75".into());
        assert_eq!(d.charge_time_text(), None);
        d.vars.insert("driver.parameter.chargetime".into(), "21600".into());
        assert_eq!(d.charge_time_text().as_deref(), Some("1 h 30 min"));
        d.vars.insert("ups.load".into(), "11".into());
        assert_eq!(
            d.detail_lines(true),
            ["Battery charge: 75 %", "Full charge in: 1 h 30 min", "Load: 11 %"]
        );
        assert_eq!(d.load_text().as_deref(), Some("11 %"));
        // On battery nothing recharges, and at a full charge there is nothing to estimate.
        d.vars.insert("ups.status".into(), "OB".into());
        assert_eq!(d.charge_time_text(), None);
        d.vars.insert("ups.status".into(), "OL".into());
        d.vars.insert("battery.charge".into(), "100".into());
        assert_eq!(d.charge_time_text(), None);
    }

    #[test]
    fn what_the_ups_did_not_report_is_marked() {
        let mut d = UpsData::default();
        d.vars.insert("ups.load".into(), "11".into());
        assert_eq!(d.load_power_text(), None);
        d.add("ups.power.nominal", "1380".into());
        d.add("battery.runtime", "1800".into());
        assert_eq!(d.load_power_text().as_deref(), Some("≈ 152 VA"));
        assert_eq!(d.runtime_text().as_deref(), Some("≈ 30 min"));
        assert_eq!(d.detail_lines(true), ["Estimated runtime: ≈ 30 min", "Load: 11 % (≈ 152 VA)"]);
        // The easy interface: the essentials, in plain words.
        d.vars.insert("ups.status".into(), "OB DISCHRG".into());
        d.vars.insert("battery.charge".into(), "64".into());
        assert_eq!(d.detail_lines(false), ["Battery: 64 %", "Time on battery: ≈ 30 min"]);
        assert_eq!(
            d.plain_state(),
            (
                "The power is out".to_string(),
                "The UPS is running your devices on its battery.".to_string()
            )
        );
        d.vars.insert("ups.status".into(), "CAL".into());
        assert_eq!(
            d.plain_state(),
            ("The state of the UPS is not clear".to_string(), "Calibration".to_string())
        );
        // In bypass or off the UPS answers, and protects nothing: neither unknown nor on line.
        for (status, note) in [("OL BYPASS", "bypass"), ("OFF", "is off")] {
            d.vars.insert("ups.status".into(), status.into());
            assert_eq!(d.level(), Level::Unprotected);
            let (title, said) = d.plain_state();
            assert_eq!(title, "Your devices are not protected");
            assert!(said.contains(note), "{said}");
        }
        d.vars.insert("ups.status".into(), "OB BYPASS".into());
        assert_eq!(d.level(), Level::OnBattery);
        // A power the UPS measures is shown as it is.
        d.vars.insert("ups.realpower".into(), "140".into());
        assert_eq!(d.load_power_text().as_deref(), Some("140 W"));
    }
}
