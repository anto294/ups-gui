//! The report for an issue: one text file with what it takes to understand a problem, made here
//! and sent by no one but the user, who can read it first.
//!
//! It is in English whatever the language of the session, for who reads the issues. What tells
//! who the user is stays out: their name and that of the computer, serial numbers, passwords,
//! the addresses of the network.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io};

use crate::config::{self, Config};
use crate::nut::{self, Reading};
use crate::{history, i18n, launch, samples, setup, usb, HOMEPAGE, VERSION};

/// The option of the command line that writes the report on the terminal.
pub const OPTION: &str = "--report";

/// The name of the file.
const FILE: &str = "ups-gui-report.txt";

/// What it starts with.
const INTRODUCTION: &str = "ups-gui report\n\n\
    Names, serial numbers, passwords and addresses are left out. Read it before you send it.\n";

/// What stands for something left out.
const HIDDEN: &str = "[hidden]";

/// What stands for an address of a network.
const ADDRESS: &str = "[address]";

/// The words in the name of a variable of NUT whose value tells who the user is, or opens
/// something.
const PRIVATE: [&str; 11] = [
    "serial",
    "macaddr",
    "contact",
    "location",
    "community",
    "passw",
    "secname",
    "login",
    "username",
    "ups.id",
    "asset",
];

/// The shortest private value looked for in the rest of the report too: a shorter one would be
/// found inside what has nothing to do with it.
const MIN_LENGTH: usize = 4;

/// How many lines of each record are of use.
const LINES: usize = 40;

/// The seconds a program of the system has to answer.
const PATIENCE: &str = "10";

/// The services of NUT, in the words of systemd.
const UNITS: &str = "nut*";

/// The service of the guided setup that has NUT sleep with the computer.
const SLEEP_UNIT: &str = "ups-gui-nut-sleep*";

// ---------------------------
//   text
// ---------------------------
/// The whole report. It asks the UPS and the system, and takes a moment.
pub fn text() -> String {
    let (cfg, unread) = match Config::read() {
        Ok(cfg) => (cfg, None),
        Err(e) => (Config::default(), Some(e)),
    };
    let reading = nut::fetch(&cfg.host, cfg.port, &cfg.ups);
    let mut private = Private::of_this_computer();
    // Settings that do not read are in the report as they are: the server is looked for in them.
    let host = unread.as_ref().and_then(|_| host_in(&settings(None)));
    let named = Config {
        host: host.unwrap_or_else(|| cfg.host.clone()),
        ..Config::default()
    };
    if !named.is_local() {
        private.hide(&named.host, "[server]");
    }
    if let Ok(reading) = &reading {
        private.hide_values(&reading.data.vars);
    }

    let mut report = INTRODUCTION.to_string();
    section(&mut report, "ups-gui", &program());
    section(&mut report, "System", &system());
    section(&mut report, "Settings", &settings(unread.as_deref()));
    section(&mut report, "NUT on this computer", &nut_here());
    section(&mut report, "USB devices", &usb_devices());
    let told = match &reading {
        Ok(reading) => values(reading),
        Err(failure) => format!("failed: {:?}\n{}", failure.cause, failure.text),
    };
    section(&mut report, "The UPS", &told);
    section(
        &mut report,
        "Blackouts (start, end, lowest charge, state, first charge, load, voltage after a minute, charge measured, model)",
        &last_lines(&history::path()),
    );
    section(
        &mut report,
        "Readings (time, charge, load, voltage)",
        &last_lines(&samples::path()),
    );
    section(
        &mut report,
        "Messages of ups-gui",
        &messages(&[
            "--user",
            "_COMM=ups-gui",
            "+",
            "_COMM=ups-gui-kde",
            "+",
            "_COMM=ups-gui-gnome",
        ])
        .unwrap_or_else(|e| e),
    );
    section(&mut report, "Messages of NUT", &messages_of_nut());
    private.out_of(&report)
}

/// Adds a part, under its title.
fn section(report: &mut String, title: &str, text: &str) {
    let text = text.trim_end();
    let text = if text.is_empty() { "nothing" } else { text };
    let _ = write!(report, "\n== {title} ==\n{text}\n");
}

// ---------------------------
//   The parts
// ---------------------------
/// What ups-gui is made of here.
fn program() -> String {
    let window = launch::window_command("", None).map_or_else(
        || "none installed".to_string(),
        |command| command.get_program().to_string_lossy().into_owned(),
    );
    format!(
        "version: {VERSION}\nprogram: {}\nwindow: {window}\nicon running: {}\nstarts at login: {}\nlanguage: {}",
        env::current_exe().map_or_else(|e| e.to_string(), |path| path.display().to_string()),
        config::lock_held(config::TRAY_LOCK),
        config::autostart_enabled(),
        i18n::language(),
    )
}

/// The distribution, the kernel and the desktop.
fn system() -> String {
    let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .unwrap_or("unknown")
        .trim_matches('"');
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    // As the records below count it.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let of_env = |name: &str| env::var(name).unwrap_or_default();
    // It may keep NUT out of its own files, and the log of NUT only says that a permission is missing.
    let selinux = fs::read_to_string("/sys/fs/selinux/enforce").map_or("none", |enforce| match enforce.trim() {
        "1" => "enforcing",
        _ => "permissive",
    });
    format!(
        "time: {now}\ndistribution: {name}\nkernel: {} {}\ndesktop: {}\nsession: {}\nsystemd: {}\nselinux: {selinux}",
        kernel.trim(),
        env::consts::ARCH,
        of_env("XDG_CURRENT_DESKTOP"),
        of_env("XDG_SESSION_TYPE"),
        Path::new("/run/systemd/system").is_dir(),
    )
}

/// The settings as their file has them.
fn settings(unread: Option<&str>) -> String {
    let text = fs::read_to_string(config::config_path()).unwrap_or_else(|_| "none saved: the defaults".to_string());
    match unread {
        Some(error) => format!("cannot be read: {error}\n{text}"),
        None => text,
    }
}

/// The server a text of the settings names, whatever is wrong with the rest of it.
fn host_in(settings: &str) -> Option<String> {
    let (_, value) = settings
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == "host")?;
    let value = value.split('#').next().unwrap_or_default();
    Some(value.trim().trim_matches(['"', '\'']).trim().to_string())
}

/// What there is of NUT, and whether it runs.
fn nut_here() -> String {
    format!(
        "upsd installed: {}\nupsd running: {}\nupsmon running: {}\nsettings in: {}\nsleeps with the computer: {}\n\
         files that worked kept for a repair: {}\n{}",
        nut::upsd_installed(),
        nut::upsd_running(),
        nut::upsmon_running(),
        nut::conf_dir(),
        setup::sleep_service().map_or_else(|| "false".to_string(), |file| format!("true, by {file}")),
        setup::can_repair(),
        output(
            "systemctl",
            &["list-units", "--all", "--plain", "--no-legend", "--no-pager", UNITS]
        )
        .unwrap_or_else(|e| e),
    )
}

/// The ids of what is plugged in, by which a UPS NUT does not know can be told; a name only for
/// the UPSes.
fn usb_devices() -> String {
    let upses = usb::connected();
    usb::ids_connected()
        .iter()
        .map(|id| match upses.iter().find(|ups| ups.id == id) {
            Some(ups) => format!("{id} {} (UPS, driver {})\n", ups.name, ups.driver),
            None => format!("{id}\n"),
        })
        .collect::<Vec<_>>()
        .concat()
}

/// Every variable of the UPS, but for what is private in them.
fn values(reading: &Reading) -> String {
    let watched = reading
        .data
        .watched
        .map_or("not known", |watched| if watched { "yes" } else { "no" });
    let mut text = format!(
        "UPSes of the server: {}\nupsmon of this computer logged in: {watched}\n",
        reading.available.join(", ")
    );
    for (key, value) in &reading.data.vars {
        let value = if is_private(key) { HIDDEN } else { value };
        let _ = writeln!(text, "{key}: {value}");
    }
    text
}

/// The last lines of a file ups-gui keeps.
fn last_lines(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

/// The last messages the journal of the system has, of those asked for.
fn messages(which: &[&str]) -> Result<String, String> {
    let lines = LINES.to_string();
    let mut args = vec![
        "--no-hostname",
        "--no-pager",
        "--quiet",
        "--output=short-iso",
        "--lines",
        &lines,
    ];
    args.extend(which);
    output("journalctl", &args)
}

/// Those of NUT, which the system may keep from a user who is no administrator: then how to have
/// them.
fn messages_of_nut() -> String {
    messages(&["--unit", UNITS, "--unit", SLEEP_UNIT])
        .ok()
        .filter(|told| !told.is_empty())
        .unwrap_or_else(|| {
            format!("not readable from here; an administrator has them with: sudo journalctl --unit '{UNITS}' --lines {LINES}")
        })
}

/// What a program of the system writes, in English; why it failed, when it did.
fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let ran = Command::new("timeout")
        .arg(PATIENCE)
        .arg(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output();
    match ran {
        Ok(output) if output.status.success() => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        Ok(output) => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
        Err(e) => Err(format!("{program}: {e}")),
    }
}

// ---------------------------
//   Private
// ---------------------------
/// Whether the value of a variable of NUT is to be left out.
fn is_private(key: &str) -> bool {
    let key = key.to_lowercase();
    PRIVATE.iter().any(|word| key.contains(word))
}

/// What is taken out of the report wherever it is, and what is put in its place.
#[derive(Default)]
struct Private(Vec<(String, &'static str)>);

// ---------------------------
//   Private impl
// ---------------------------
impl Private {
    /// The name of the user, of their home and of the computer.
    fn of_this_computer() -> Self {
        let mut private = Self::default();
        let home = env::var("HOME").unwrap_or_default();
        if home.len() > 1 {
            private.hide(&home, "~");
        }
        for name in ["USER", "LOGNAME"] {
            private.hide(&env::var(name).unwrap_or_default(), "[user]");
        }
        private.hide(
            Path::new(&home)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
            "[user]",
        );
        let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        private.hide(&host, "[computer]");
        private
    }

    /// Has a text left out; one that names nothing, such as "localhost" or "root", stays.
    fn hide(&mut self, text: &str, instead: &'static str) {
        let text = text.trim();
        if !["", "localhost", "root"].contains(&text) && !self.0.iter().any(|(known, _)| known == text) {
            self.0.push((text.to_string(), instead));
            // The longest first: one may be a part of another.
            self.0.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        }
    }

    /// Has the private values of a UPS left out of the messages too.
    fn hide_values(&mut self, vars: &BTreeMap<String, String>) {
        for (_, value) in vars.iter().filter(|(key, _)| is_private(key)) {
            // A UPS with no serial number may give a row of zeros, or of spaces.
            if value.trim().len() >= MIN_LENGTH && value.chars().any(|c| c.is_alphanumeric() && c != '0') {
                self.hide(value, HIDDEN);
            }
        }
    }

    /// A text without any of it, nor the addresses of a network.
    fn out_of(&self, text: &str) -> String {
        let text = self.0.iter().fold(text.to_string(), |text, (private, instead)| {
            replace_word(&text, private, instead)
        });
        without_addresses(&text)
    }
}

/// A text with a word changed for another wherever it stands by itself: "lab" is not in "label".
fn replace_word(text: &str, word: &str, instead: &str) -> String {
    let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices(word) {
        let end = at + word.len();
        if !inside(text[..at].chars().next_back()) && !inside(text[end..].chars().next()) {
            out.push_str(&text[from..at]);
            out.push_str(instead);
            from = end;
        }
    }
    out + &text[from..]
}

/// A text without the addresses of a network, but for those of the computer itself.
fn without_addresses(text: &str) -> String {
    let part = |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        // A full stop, or the colon of a message, may follow it; a port too.
        let bare = word.trim_end_matches(['.', ':']);
        let (address, tail) = match bare.split_once(':') {
            Some((before, _)) if before.parse::<Ipv4Addr>().is_ok() => word.split_at(before.len()),
            _ => word.split_at(bare.len()),
        };
        out.push_str(if is_address(address) { ADDRESS } else { address });
        out.push_str(tail);
        let next = after.find(part).unwrap_or(after.len());
        out.push_str(&after[..next]);
        rest = &after[next..];
    }
    out
}

/// Whether a word is the address of another computer, or that of a network card.
fn is_address(word: &str) -> bool {
    let card = || {
        let parts: Vec<&str> = word.split(':').collect();
        parts.len() == 6 && parts.iter().all(|part| part.len() == 2)
    };
    if let Ok(address) = word.parse::<Ipv4Addr>() {
        return !address.is_loopback() && !address.is_unspecified();
    }
    if let Ok(address) = word.parse::<Ipv6Addr>() {
        return !address.is_loopback() && !address.is_unspecified();
    }
    card()
}

// ---------------------------
//   save
// ---------------------------
/// Writes the report where the user finds it, the folder of the downloads or the home; the answer
/// is the file. One from before is written over.
pub fn save(text: &str) -> io::Result<PathBuf> {
    let path = folder().join(FILE);
    fs::write(&path, text)?;
    Ok(path)
}

/// The folder of the downloads, as the desktop names it; the home where there is none.
fn folder() -> PathBuf {
    let home = config::home();
    let dirs = fs::read_to_string(config::xdg_config().join("user-dirs.dirs")).unwrap_or_default();
    downloads_in(&dirs, &home).filter(|dir| dir.is_dir()).unwrap_or(home)
}

/// The folder of the downloads a list of those of the user has: XDG_DOWNLOAD_DIR="$HOME/Downloads".
fn downloads_in(dirs: &str, home: &Path) -> Option<PathBuf> {
    let dir = dirs
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim_matches('"');
    Some(match dir.strip_prefix("$HOME/") {
        Some(inside) => home.join(inside),
        None => PathBuf::from(dir),
    })
}

/// The page where a problem is told, with its form open.
pub fn issue_page() -> String {
    format!("{HOMEPAGE}/issues/new?template=bug.yml")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeUpsd, HOST};

    #[test]
    fn what_tells_who_the_user_is_stays_out() {
        let mut private = Private::default();
        private.hide("/home/ada", "~");
        private.hide("ada", "[user]");
        private.hide("lab", "[computer]");
        private.hide("localhost", "[server]");
        private.hide("", "[user]");
        assert_eq!(
            private.out_of("ada@lab: /home/ada/.config of ada, label of adapter on localhost"),
            "[user]@[computer]: ~/.config of [user], label of adapter on localhost"
        );
    }

    #[test]
    fn the_server_is_found_in_settings_that_do_not_read() {
        let of = |text: &str| host_in(text);
        assert_eq!(of("port = \nhost = \"nas.lan\" # mine\n"), Some("nas.lan".to_string()));
        assert_eq!(of("host='nas'\nport = x"), Some("nas".to_string()));
        assert_eq!(of("host = nas"), Some("nas".to_string()));
        assert_eq!(of("# host = \"nas\"\nport = x"), None);
        assert_eq!(of("none saved: the defaults"), None);
    }

    #[test]
    fn the_addresses_of_the_network_stay_out_and_what_looks_like_one_stays() {
        for (text, told) in [
            ("192.168.1.20 does not answer.", "[address] does not answer."),
            ("from 10.0.0.7:3493.", "from [address]:3493."),
            ("listening on 127.0.0.1 port 3493", "listening on 127.0.0.1 port 3493"),
            ("[::1]:3493 and [fe80::1c2:3ff]", "[::1]:3493 and [[address]]"),
            ("card 00:20:85:ab:cd:ef", "card [address]"),
            ("2026-12-16T12:28:33+0100 0665:5161", "2026-12-16T12:28:33+0100 0665:5161"),
            ("kernel 7.3.8-arch1-1, NUT 2.8.1", "kernel 7.3.8-arch1-1, NUT 2.8.1"),
            ("è già così: ≈ 5", "è già così: ≈ 5"),
        ] {
            assert_eq!(without_addresses(text), told);
        }
    }

    #[test]
    fn the_private_values_of_a_ups_stay_out_of_the_messages_too() {
        let fake = FakeUpsd::with_ups("office");
        fake.set("office", "ups.serial", "AB1234");
        fake.set("office", "device.serial", "0000");
        fake.set("office", "driver.parameter.community", "secret");
        let reading = nut::fetch(HOST, fake.port(), "").unwrap();
        let told = values(&reading);
        assert!(
            told.contains("ups.serial: [hidden]\n") && told.contains("community: [hidden]\n"),
            "{told}"
        );
        assert!(told.contains("battery.charge: 100\n") && told.starts_with("UPSes of the server: office\n"));

        let mut private = Private::default();
        private.hide_values(&reading.data.vars);
        assert_eq!(
            private.out_of("serial AB1234, code 0000, community secret"),
            "serial [hidden], code 0000, community [hidden]"
        );
    }

    #[test]
    fn the_report_has_every_part_and_the_end_of_the_records() {
        let mut report = String::new();
        section(&mut report, "One", "a\n\n");
        section(&mut report, "Two", "");
        assert_eq!(report, "\n== One ==\na\n\n== Two ==\nnothing\n");

        let path = env::temp_dir().join(format!("ups-gui-report-test-{}", std::process::id()));
        let rows: Vec<String> = (1..=100).map(|row| row.to_string()).collect();
        fs::write(&path, rows.join("\n")).unwrap();
        let last = last_lines(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!((last.lines().next(), last.lines().count()), (Some("61"), LINES));
        assert_eq!(last_lines(&path), "");
    }

    #[test]
    fn the_file_goes_where_the_desktop_keeps_the_downloads() {
        let home = Path::new("/home/ada");
        let dirs = "# a comment\nXDG_DESKTOP_DIR=\"$HOME/Scrivania\"\nXDG_DOWNLOAD_DIR=\"$HOME/Scaricati\"\n";
        assert_eq!(downloads_in(dirs, home), Some(PathBuf::from("/home/ada/Scaricati")));
        assert_eq!(downloads_in("XDG_DOWNLOAD_DIR=\"/data\"", home), Some(PathBuf::from("/data")));
        assert_eq!(downloads_in("", home), None);
        assert!(issue_page().ends_with("/issues/new?template=bug.yml"));
    }
}
