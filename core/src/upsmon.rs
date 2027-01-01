//! The setup of upsmon, the part of NUT that shuts this computer down as a service, with no one
//! logged in. It is a script, for the UPS and the limit of the settings: the user reads it and
//! runs it, or the guided setup does (tray/src/setup.rs).

use crate::config::{Config, ShutdownWhen};
use crate::i18n::{t, tf};
use crate::nut::{self, UpsData};

/// The option of ups-gui that writes the script.
pub const OPTION: &str = "--upsmon-setup";

/// The command the user runs.
pub const COMMAND: &str = "ups-gui --upsmon-setup | sudo sh";

/// The user upsmon logs in to upsd as, where the script set it up.
pub const USER: &str = "ups-gui";

/// The script, with a mark where its values go.
const SCRIPT: &str = include_str!("upsmon-setup.sh");

/// The mark.
const VALUES: &str = "@VALUES@";

/// The variables of ups.conf that tell the driver when the battery is almost empty.
const CHARGE: &str = "override.battery.charge.low";
const RUNTIME: &str = "override.battery.runtime.low";

/// The port upsd listens on when nothing says otherwise.
const UPSD_PORT: u16 = 3493;

// ---------------------------
//   script
// ---------------------------
/// The script for the UPS and the limit of the settings, read from the server; an error, for the
/// user, when upsmon cannot be set up from here.
pub fn script(cfg: &Config) -> Result<String, String> {
    if !cfg.is_local() {
        return Err(tf("upsmon.not_local", &[&cfg.host.trim()]));
    }
    let reading = nut::fetch(&cfg.host, cfg.port, &cfg.ups).map_err(|failure| failure.text)?;
    build(&reading.data, cfg, nut::conf_dir())
}

/// The script for a UPS with those settings, on a computer whose NUT keeps its files there.
fn build(data: &UpsData, cfg: &Config, conf: &str) -> Result<String, String> {
    // The name goes in a script of root and in the files of NUT: nothing but a plain one does.
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if data.name.is_empty() || data.name.starts_with('-') || !data.name.chars().all(plain) {
        return Err(tf("upsmon.odd_name", &[&data.name]));
    }
    let limit = limit(data, cfg)?;
    let server = match cfg.port {
        UPSD_PORT => "localhost".to_string(),
        port => format!("localhost:{port}"),
    };
    let done = match limit {
        Some((RUNTIME, secs)) => tf("upsmon.done", &[&nut::duration_text(u64::from(secs))]),
        Some((_, percent)) => tf("upsmon.done", &[&format!("{percent}\u{a0}%")]),
        None => t("upsmon.done_low").to_string(),
    };
    let (name, value) = limit.map_or_else(Default::default, |(name, value)| (name, value.to_string()));
    let values = [
        ("conf", conf),
        ("user", USER),
        ("ups", &data.name),
        ("server", &server),
        ("limit_name", name),
        ("limit_value", &value),
        ("text_root", t("upsmon.root")),
        ("text_missing", t("upsmon.missing")),
        ("text_systemd", t("upsmon.systemd")),
        ("text_others", t("upsmon.others")),
        ("text_not_yet", t("upsmon.not_yet")),
        ("text_done", &done),
        ("text_undo", t("upsmon.undo")),
    ]
    .map(|(name, value)| format!("{name}={}", quoted(value)));
    Ok(SCRIPT.replace(VALUES, &values.join("\n")))
}

/// The limit for the driver: its variable in ups.conf and its value; None to go by what the UPS
/// says of its battery, which is when upsmon gives the order the settings may wait for. The time on
/// battery has none: the charge of the settings stands in for it. A UPS that does not give what the
/// limit is of would never reach it, and the computer would never shut down.
fn limit(data: &UpsData, cfg: &Config) -> Result<Option<(&'static str, u32)>, String> {
    if cfg.shutdown == ShutdownWhen::Fsd {
        return Ok(None);
    }
    if cfg.shutdown == ShutdownWhen::Runtime {
        // Of the UPS itself, not worked out here: the driver has to know it.
        return match data.number("battery.runtime") {
            Some(_) => Ok(Some((RUNTIME, cfg.shutdown_runtime * 60))),
            None => Err(t("upsmon.no_runtime").to_string()),
        };
    }
    match data.number("battery.charge") {
        Some(_) => Ok(Some((CHARGE, u32::from(cfg.shutdown_charge)))),
        None => Err(t("upsmon.no_charge").to_string()),
    }
}

/// A text as a word of the shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the script finds upsmon to watch already, with those lines in upsmon.conf.
    fn watched(lines: &str) -> Vec<String> {
        // The tests run at the same time: a folder for each.
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ups-gui-watched-test-{}-{count}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("upsmon.conf"), lines).unwrap();
        let start = SCRIPT.find("watched() {").unwrap();
        let end = start + SCRIPT[start..].find("\n}\n").unwrap();
        let output = std::process::Command::new("sh")
            .args([
                "-euc",
                &format!("conf='{}' user={USER}\n{}\n}}\nwatched", dir.display(), &SCRIPT[start..end]),
            ])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().lines().map(String::from).collect()
    }

    #[test]
    fn a_ups_of_another_computer_is_not_taken_for_the_one_here() {
        // A NAS calls its own "ups" too.
        assert_eq!(
            watched("MONITOR ups@192.168.1.10 1 monuser secret slave\n"),
            ["ups@192.168.1.10"]
        );
        assert_eq!(
            watched("MONITOR \"ups@nas:3493\" 1 me \"a secret\" secondary\n"),
            ["ups@nas:3493"]
        );
        let here = String::from_utf8(std::process::Command::new("uname").arg("-n").output().unwrap().stdout).unwrap();
        for host in [
            "",
            "@localhost",
            "@localhost:3493",
            "@127.0.0.1",
            "@[::1]:3493",
            &format!("@{}", here.trim()),
        ] {
            assert_eq!(
                watched(&format!("MONITOR ups{host} 1 me secret primary\n")),
                ["ups"],
                "{host}"
            );
        }
    }

    #[test]
    fn what_upsmon_watches_for_ups_gui_or_for_no_one_is_not_of_someone_else() {
        assert_eq!(
            watched("# MONITOR ups@nas 1 me secret secondary\nMINSUPPLIES 1\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            watched("MONITOR ups@localhost 1 ups-gui secret primary\n"),
            Vec::<String>::new()
        );
        // As the NUT of openSUSE is installed.
        assert_eq!(
            watched("MONITOR myups@localhost 1 upsmaster @UPSD_INITIAL_MASTER_PASSWORD@ master\n"),
            Vec::<String>::new()
        );
    }

    /// A UPS of that name, with a charge and no runtime.
    fn ups(name: &str) -> UpsData {
        let mut data = UpsData {
            name: name.into(),
            ..UpsData::default()
        };
        data.vars.insert("battery.charge".into(), "90".into());
        data
    }

    #[test]
    fn the_script_has_the_ups_and_the_limit_of_the_settings() {
        let cfg = Config {
            shutdown_charge: 45,
            port: 3500,
            ..Config::default()
        };
        let script = build(&ups("my_ups-1"), &cfg, "/etc/nut").unwrap();
        for line in [
            "conf='/etc/nut'",
            "ups='my_ups-1'",
            "server='localhost:3500'",
            "limit_name='override.battery.charge.low'",
            "limit_value='45'",
            "text_done='upsmon is at work: in a blackout it shuts this computer down at 45\u{a0}%, with no one logged in too.'",
        ] {
            assert!(script.lines().any(|l| l == line), "{line}");
        }
        assert!(!script.contains(VALUES));
    }

    #[test]
    fn the_word_of_the_ups_takes_no_limit() {
        let cfg = Config {
            shutdown: ShutdownWhen::Fsd,
            ..Config::default()
        };
        // Not even a charge is needed.
        let mut data = ups("u");
        data.vars.clear();
        let script = build(&data, &cfg, "/etc/nut").unwrap();
        assert!(script.contains("limit_name=''") && script.contains("limit_value=''"));
        assert!(script.contains("when the UPS says its battery is almost empty"));
    }

    #[test]
    fn no_script_where_the_computer_would_never_shut_down() {
        let cfg = Config {
            shutdown: ShutdownWhen::Runtime,
            ..Config::default()
        };
        assert!(build(&ups("u"), &cfg, "/etc/nut").is_err());
        let mut data = ups("u");
        data.vars.insert("battery.runtime".into(), "900".into());
        let script = build(&data, &cfg, "/etc/nut").unwrap();
        assert!(script.contains("limit_name='override.battery.runtime.low'\nlimit_value='300'"));
        data.vars.clear();
        assert!(build(&data, &Config::default(), "/etc/nut").is_err());
        let client = Config {
            host: "nas.lan".into(),
            ..Config::default()
        };
        assert!(super::script(&client).unwrap_err().contains("nas.lan"));
    }

    #[test]
    fn a_name_that_is_not_plain_never_reaches_the_shell() {
        for name in ["", "-rf", "a b", "u';reboot;'", "$(id)", "a\nb"] {
            assert!(build(&ups(name), &Config::default(), "/etc/nut").is_err(), "{name}");
        }
        assert_eq!(quoted("l'UPS"), r"'l'\''UPS'");
    }
}
