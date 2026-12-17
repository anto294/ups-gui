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
    let (name, value) = limit(data, cfg)?;
    let server = match cfg.port {
        UPSD_PORT => "localhost".to_string(),
        port => format!("localhost:{port}"),
    };
    let limit = format!("{name} = {value}");
    let done = tf(
        "upsmon.done",
        &[&if cfg.shutdown == ShutdownWhen::Runtime {
            nut::duration_text(u64::from(value))
        } else {
            format!("{value} %")
        }],
    );
    let value = value.to_string();
    let values = [
        ("conf", conf),
        ("user", USER),
        ("ups", &data.name),
        ("server", &server),
        ("limit", &limit),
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

/// The limit for the driver: its variable in ups.conf and its value. The time on battery has none:
/// the charge of the settings stands in for it. A UPS that does not give what the limit is of
/// would never reach it, and the computer would never shut down.
fn limit(data: &UpsData, cfg: &Config) -> Result<(&'static str, u32), String> {
    if cfg.shutdown == ShutdownWhen::Runtime {
        // Of the UPS itself, not worked out here: the driver has to know it.
        return match data.number("battery.runtime") {
            Some(_) => Ok(("override.battery.runtime.low", cfg.shutdown_runtime * 60)),
            None => Err(t("upsmon.no_runtime").to_string()),
        };
    }
    match data.number("battery.charge") {
        Some(_) => Ok(("override.battery.charge.low", u32::from(cfg.shutdown_charge))),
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
            "limit='override.battery.charge.low = 45'",
            "text_done='upsmon is at work: in a blackout it shuts this computer down at 45 %, with no one logged in too.'",
        ] {
            assert!(script.lines().any(|l| l == line), "{line}");
        }
        assert!(!script.contains(VALUES));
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
        assert!(script.contains("override.battery.runtime.low = 300"));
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
