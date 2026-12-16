//! What to do when a reading fails: what is missing, and the steps that put it right. A first
//! start with no NUT yet, a server that does not listen, a UPS upsd does not know, a driver that
//! lost its UPS: each has its own.

use crate::config::{self, Config};
use crate::i18n::{t, tf};
use crate::nut::{self, Cause, Failure};

// ---------------------------
//   Guide
// ---------------------------
/// The way out of a failed reading, in the language of the session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guide {
    /// What is missing, in one line.
    pub title: String,
    /// What to do, in order.
    pub steps: Vec<String>,
    /// Another way out, when there is one; empty otherwise.
    pub aside: String,
    /// Whether the guided setup is the way out: NUT is missing here, stopped, or has no UPS.
    pub setup: bool,
}

// ---------------------------
//   Local
// ---------------------------
/// What this computer tells of its own NUT.
#[derive(Clone, Copy, Debug)]
pub struct Local {
    /// Whether upsd is installed.
    pub installed: bool,
    /// Whether upsd runs.
    pub running: bool,
    /// The folder of the settings of NUT.
    pub conf: &'static str,
}

// ---------------------------
//   Local impl
// ---------------------------
impl Local {
    /// Looks at this computer.
    pub fn probe() -> Self {
        Self {
            installed: nut::upsd_installed(),
            running: nut::upsd_running(),
            conf: nut::conf_dir(),
        }
    }
}

// ---------------------------
//   guide
// ---------------------------
/// The way out of a failure, with those settings, on this computer.
pub fn guide(failure: &Failure, cfg: &Config) -> Guide {
    build(failure, cfg, Local::probe())
}

/// The way out of settings that cannot be read, for that reason: no reading can be trusted to be
/// of the server the user chose.
pub fn unreadable(error: &str) -> Guide {
    let path = config::config_path();
    Guide {
        title: t("guide.unreadable").to_string(),
        steps: vec![
            tf("guide.unreadable_fix", &[&path.display(), &error]),
            t("guide.unreadable_save").to_string(),
        ],
        aside: t("guide.unreadable_off").to_string(),
        setup: false,
    }
}

/// The way out of a failure, with those settings, on a computer that tells that of its NUT.
fn build(failure: &Failure, cfg: &Config, local: Local) -> Guide {
    let host = cfg.host.trim();
    let here = cfg.is_local();
    let conf = local.conf;
    let text = |key: &'static str| t(key).to_string();
    let elsewhere = || text("guide.elsewhere");
    let (title, steps, aside) = match &failure.cause {
        Cause::NoServer if here && !local.installed => (
            text("guide.no_nut"),
            vec![
                text("guide.install"),
                tf("guide.describe", &[&conf]),
                tf("guide.mode", &[&conf]),
                text("guide.start"),
            ],
            elsewhere(),
        ),
        Cause::NoServer if here && !local.running => (
            text("guide.not_running"),
            vec![
                tf("guide.describe", &[&conf]),
                tf("guide.mode", &[&conf]),
                text("guide.start"),
                text("guide.start_log"),
            ],
            elsewhere(),
        ),
        Cause::NoServer if here => (
            tf("guide.wrong_port", &[&cfg.port]),
            vec![tf("guide.port_setting", &[&conf]), tf("guide.listen_local", &[&conf])],
            String::new(),
        ),
        Cause::NoServer => (
            tf("guide.no_server", &[&host]),
            vec![
                text("guide.address"),
                text("guide.listen_network"),
                tf("guide.firewall", &[&cfg.port]),
            ],
            String::new(),
        ),
        Cause::NoUps => (
            text("guide.no_ups"),
            vec![
                if here {
                    tf("guide.describe", &[&conf])
                } else {
                    tf("guide.describe_there", &[&host])
                },
                text("guide.restart"),
            ],
            String::new(),
        ),
        Cause::NotFound(available) => (
            tf("guide.not_found", &[&cfg.ups.trim()]),
            vec![if available.is_empty() {
                text("guide.choose_again")
            } else {
                tf("guide.choose", &[&available.join(", ")])
            }],
            String::new(),
        ),
        Cause::Driver => (
            text("guide.driver"),
            vec![text("guide.cable"), text("guide.restart_driver"), text("guide.driver_log")],
            String::new(),
        ),
        Cause::Denied => (tf("guide.denied", &[&host]), vec![text("guide.allow")], String::new()),
        Cause::Other => (text("tray.unreachable"), vec![text("window.check")], String::new()),
    };
    let setup = match failure.cause {
        Cause::NoServer => here && !local.running,
        Cause::NoUps => here,
        _ => false,
    };
    if setup && !cfg.advanced {
        // The easy interface leaves the files and the commands to the guided setup.
        return Guide {
            title: text("guide.easy_setup"),
            steps: vec![text("guide.easy_setup_note")],
            aside: String::new(),
            setup,
        };
    }
    Guide {
        title,
        steps,
        aside,
        setup,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failure of that cause.
    fn failure(cause: Cause) -> Failure {
        Failure {
            cause,
            text: String::new(),
        }
    }

    /// A computer with NUT in that state.
    fn local(installed: bool, running: bool) -> Local {
        Local {
            installed,
            running,
            conf: "/etc/nut",
        }
    }

    #[test]
    fn a_first_start_is_told_what_this_computer_lacks() {
        let cfg = Config {
            advanced: true,
            ..Config::default()
        };
        let none = build(&failure(Cause::NoServer), &cfg, local(false, false));
        assert_eq!(none.title, "NUT does not seem to be installed on this computer");
        assert!(none.steps[0].starts_with("Install NUT"));
        assert!(none.steps[1].contains("/etc/nut/ups.conf"));
        assert!(none.aside.contains("choose Client"));

        let stopped = build(&failure(Cause::NoServer), &cfg, local(true, false));
        assert_eq!(stopped.title, "upsd, the server of NUT, is not running");
        assert!(stopped.steps.iter().any(|step| step.contains("systemctl enable --now")));

        let deaf = build(&failure(Cause::NoServer), &cfg, local(true, true));
        assert_eq!(deaf.title, "upsd is running, but does not answer on port 3493");
        assert_eq!(deaf.aside, "");
    }

    #[test]
    fn the_guided_setup_is_offered_where_it_helps() {
        let offered = |cause: Cause, host: &str, advanced: bool, running: bool| {
            let cfg = Config {
                host: host.into(),
                advanced,
                ..Config::default()
            };
            let guide = build(&failure(cause), &cfg, local(true, running));
            (guide.setup, guide.steps.len())
        };
        // The easy interface has one thing to do; the advanced one keeps the steps beside it.
        assert_eq!(offered(Cause::NoServer, "localhost", false, false), (true, 1));
        assert_eq!(offered(Cause::NoServer, "localhost", true, false), (true, 4));
        assert_eq!(offered(Cause::NoUps, "localhost", false, true), (true, 1));
        // A server that runs on another port, another computer, a cable that came off: not for it.
        assert_eq!(offered(Cause::NoServer, "localhost", false, true), (false, 2));
        assert_eq!(offered(Cause::NoServer, "nas", false, false), (false, 3));
        assert_eq!(offered(Cause::NoUps, "nas", false, true), (false, 2));
        assert_eq!(offered(Cause::Driver, "localhost", false, true), (false, 3));
    }

    #[test]
    fn a_server_and_its_upses_have_their_own_steps() {
        let cfg = Config {
            host: "nas.lan".into(),
            ups: "office".into(),
            ..Config::default()
        };
        // What this computer has of NUT says nothing of a server elsewhere.
        let away = build(&failure(Cause::NoServer), &cfg, local(false, false));
        assert_eq!(away.title, "The NUT server nas.lan does not answer");
        assert!(away.steps.iter().any(|step| step.contains("port 3493")));

        let empty = build(&failure(Cause::NoUps), &cfg, local(true, true));
        assert!(empty.steps[0].starts_with("On nas.lan, describe the UPS"));

        let other = build(
            &failure(Cause::NotFound(vec!["a".into(), "b".into()])),
            &cfg,
            local(true, true),
        );
        assert_eq!(other.title, "upsd has no UPS called office");
        assert_eq!(other.steps, ["Choose one of its UPSes in the settings: a, b."]);

        let driver = build(&failure(Cause::Driver), &cfg, local(true, true));
        assert_eq!(driver.title, "The driver of the UPS does not answer");
        assert_eq!(driver.steps.len(), 3);

        let unknown = build(&failure(Cause::Other), &cfg, local(true, true));
        assert_eq!(unknown.title, "UPS unreachable");
    }
}
