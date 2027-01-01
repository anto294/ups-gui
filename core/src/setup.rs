//! The guided setup: from a UPS just plugged in to a computer that shuts down by itself in a
//! blackout, with no terminal and no file to edit. The windows ask the questions; here are the
//! plan, in plain words, what carries it out, the settings that follow and the trial at the end.
//!
//! NUT is set up by `ups-gui --setup-nut` (tray/src/setup.rs), which the system starts as root
//! once its own window has had the password.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::{Config, ShutdownWhen, LOCAL_HOST, SHUTDOWN_CHARGES};
use crate::i18n::{self, t, tf};
use crate::nut::{self, Cause, Level};
use crate::shutdown::NutLimit;
use crate::usb::Device;
use crate::{guide, launch};

/// The option of ups-gui that sets NUT up, as root.
pub const OPTION: &str = "--setup-nut";

/// What the charge to shut down at follows, among the words of the command.
const CHARGE: &str = "charge=";

/// The word that has the UPS itself say when, in the place of a charge.
const LOW: &str = "low";

/// What the language to speak follows, after those words: as root the one of the system stands in
/// for that of the session.
const LANGUAGE: &str = "lang=";

/// The port upsd listens on once it is set up.
pub const UPSD_PORT: u16 = 3493;

/// The option of ups-gui that puts NUT back as the guided setup last saw it work, as root.
pub const REPAIR_OPTION: &str = "--repair-nut";

/// Where the guided setup keeps the files of NUT as they were the last time the UPS answered, for
/// root alone: upsd.users has passwords.
pub const GOOD_COPY: &str = "/var/lib/ups-gui/nut-good";

/// Where a repair keeps the files of NUT as they were before it.
pub const BEFORE_REPAIR: &str = "/var/lib/ups-gui/nut-before-repair";

/// The files of NUT the guided setup writes, which a repair puts back.
pub const NUT_FILES: [&str; 5] = ["ups.conf", "nut.conf", "upsd.conf", "upsd.users", "upsmon.conf"];

/// The service that has the driver of the UPS and upsmon not go through a sleep of the computer, where
/// the packages of ups-gui put it: the one loses the UPS, the other takes its battery for empty.
pub const SLEEP_PACKAGED: &str = "/usr/lib/systemd/system/ups-gui-nut-sleep.service";

/// Where the guided setup writes it when no package has brought it. systemd goes by the one here when
/// there are both.
pub const SLEEP_WRITTEN: &str = "/etc/systemd/system/ups-gui-nut-sleep.service";

/// The link systemd has while that service is on.
const SLEEP_LINK: &str = "/etc/systemd/system/sleep.target.wants/ups-gui-nut-sleep.service";

/// The program that asks for the password, and runs another as root.
const ASKS_PASSWORD: &str = "pkexec";

/// What it ends with when the password is not given.
const NOT_GIVEN: i32 = 126;

/// What it ends with when it cannot ask for it.
const CANNOT_ASK: i32 = 127;

/// The charge offered to shut down at, in percent.
const USUAL_CHARGE: u8 = 30;

/// The one offered where the charge is guessed from the voltage, which falls fast at the end.
const GUESSED_CHARGE: u8 = 50;

/// The charge ups-gui shuts down at where the shutdown waits for the word of the UPS, in percent: the
/// net for a word that comes late or never.
const NET_CHARGE: u8 = 15;

/// The same where the charge is guessed from the voltage.
const GUESSED_NET_CHARGE: u8 = 25;

/// How far above the charge the computer shuts down at the battery has to be for the trial.
const TRIAL_MARGIN: u8 = 20;

// ---------------------------
//   When
// ---------------------------
/// When this computer is to shut down in a blackout, as the guided setup asks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// At a charge of the battery, in percent.
    Charge(u8),
    /// After a time on battery, in minutes, which is for ups-gui to count: NUT has no such limit.
    /// At a charge NUT does it all the same, for when no one is logged in or the battery is short.
    Time(u32, u8),
    /// When the UPS says its battery is almost empty, which is when NUT gives its order (FSD). For a
    /// UPS plugged in here ups-gui is the net: it shuts down at a low charge, should no word come.
    Low,
    /// Never: it is left on.
    Never,
}

// ---------------------------
//   When impl
// ---------------------------
impl When {
    /// The choice the windows offer first: at the first setup the usual charge, and after it what is
    /// there already. `asked_again` is for who opened the setup to change it, and may find it off.
    pub fn offered(cfg: &Config, device: Option<&Device>, now: Option<NutLimit>, asked_again: bool) -> Self {
        let charge = Self::offered_charge(cfg, device, now);
        let here = now.filter(|_| device.is_some());
        match (cfg.shutdown, here) {
            (ShutdownWhen::Time, _) => Self::Time(cfg.shutdown_time, charge),
            (_, Some(NutLimit::Low)) | (ShutdownWhen::Fsd, None) => Self::Low,
            (ShutdownWhen::Never, _) if asked_again && now.is_none() => Self::Never,
            _ => Self::Charge(charge),
        }
    }

    /// The charge shown beside the choices, whichever of them is made: the one there is already, or
    /// the usual one.
    pub fn offered_charge(cfg: &Config, device: Option<&Device>, now: Option<NutLimit>) -> u8 {
        let there = match now.filter(|_| device.is_some()) {
            Some(limit) => limit.charge(),
            None => (cfg.shutdown == ShutdownWhen::Charge).then_some(cfg.shutdown_charge),
        };
        there.map_or_else(
            || usual_charge(device),
            |charge| charge.clamp(SHUTDOWN_CHARGES.0, SHUTDOWN_CHARGES.1),
        )
    }

    /// The choice of that name, as `name` gives it, with the charge and the minutes shown beside the
    /// choices. None for any other name.
    pub fn named(name: &str, charge: u8, minutes: u32) -> Option<Self> {
        [Self::Charge(charge), Self::Time(minutes, charge), Self::Low, Self::Never]
            .into_iter()
            .find(|when| when.name() == name)
    }

    /// The name the windows know it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Charge(_) => "charge",
            Self::Time(..) => "time",
            Self::Low => "low",
            Self::Never => "never",
        }
    }

    /// The charge it shuts down at, at the latest; None when it goes by none.
    pub fn charge(self) -> Option<u8> {
        match self {
            Self::Charge(charge) | Self::Time(_, charge) => Some(charge),
            Self::Low | Self::Never => None,
        }
    }

    /// What is going to happen in a blackout with that UPS, in plain words.
    fn lines(self, device: &Device) -> Vec<String> {
        match self {
            Self::Charge(charge) => vec![tf("setup.will_shut_down", &[&charge])],
            Self::Time(minutes, charge) => vec![
                tf("setup.will_shut_down_after", &[&nut::duration_text(u64::from(minutes) * 60)]),
                tf("setup.will_shut_down_anyway", &[&charge]),
            ],
            Self::Low => vec![
                t("setup.will_shut_down_low").to_string(),
                tf("setup.will_shut_down_net", &[&net_charge(device)]),
            ],
            Self::Never => vec![t("setup.will_not_shut_down").to_string()],
        }
    }
}

// ---------------------------
//   Plan
// ---------------------------
/// What the setup is to do on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The UPS.
    pub device: Device,
    /// When the computer shuts down in a blackout.
    pub when: When,
}

// ---------------------------
//   Plan impl
// ---------------------------
impl Plan {
    /// The plan the words after the option name: "0665:5161", then "charge=30", "low" or nothing.
    /// None when they are anything else: what follows is done as root.
    pub fn from_words(words: &[String]) -> Option<Self> {
        let (id, when) = match words {
            [id] => (id, When::Never),
            [id, low] if low == LOW => (id, When::Low),
            [id, charge] => {
                let charge: u8 = charge.strip_prefix(CHARGE)?.parse().ok()?;
                if !(SHUTDOWN_CHARGES.0..=SHUTDOWN_CHARGES.1).contains(&charge) {
                    return None;
                }
                (id, When::Charge(charge))
            }
            _ => return None,
        };
        Some(Self {
            device: Device::of(id)?,
            when,
        })
    }

    /// Those words. A time on battery is not among them: it is not for NUT, nor for root.
    fn words(&self) -> Vec<String> {
        let when = match self.when {
            When::Charge(charge) | When::Time(_, charge) => Some(format!("{CHARGE}{charge}")),
            When::Low => Some(LOW.to_string()),
            When::Never => None,
        };
        [OPTION.to_string(), self.device.id.to_string()]
            .into_iter()
            .chain(when)
            .collect()
    }

    /// The same as a command, for who would rather run it in a terminal.
    pub fn command(&self) -> String {
        format!("sudo {} {}", launch::TRAY_PROGRAM, self.words().join(" "))
    }

    /// What is going to be done, in plain words, to be read before the password is given.
    pub fn lines(&self) -> Vec<String> {
        self.lines_for(nut::upsd_installed(), nut::conf_dir())
    }

    /// The same for a computer with NUT or without it, that keeps its files there.
    fn lines_for(&self, installed: bool, conf: &str) -> Vec<String> {
        (!installed)
            .then(|| t("setup.will_install").to_string())
            .into_iter()
            .chain([tf("setup.will_write", &[&conf]), t("setup.will_start").to_string()])
            .chain(self.when.lines(&self.device))
            .chain([tf("setup.will_keep", &[&GOOD_COPY])])
            .collect()
    }
}

/// Takes the language, when there is one, off the end of the words after the option name, and
/// speaks it.
pub fn speak(words: &[String]) -> &[String] {
    match words.split_last() {
        Some((last, rest)) if last.starts_with(LANGUAGE) => {
            i18n::speak(&last[LANGUAGE.len()..]);
            rest
        }
        _ => words,
    }
}

/// The charge to offer for a UPS at its first setup: higher where the charge is a guess.
fn usual_charge(device: Option<&Device>) -> u8 {
    if device.is_some_and(Device::guesses_charge) {
        GUESSED_CHARGE
    } else {
        USUAL_CHARGE
    }
}

/// The charge of the net for a UPS: higher where the charge is a guess, which falls fast at the end.
fn net_charge(device: &Device) -> u8 {
    if device.guesses_charge() {
        GUESSED_NET_CHARGE
    } else {
        NET_CHARGE
    }
}

// ---------------------------
//   Outcome
// ---------------------------
/// What came of the setup. With a name and a problem, the UPS works and the shutdown does not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The name NUT knows the UPS by; empty when it was not set up.
    pub ups: String,
    /// What went wrong, in words; empty when nothing did.
    pub problem: String,
}

/// The line that gives the name of the UPS, among those that tell each step: as in ups.conf.
pub fn name_line(ups: &str) -> String {
    format!("[{ups}]")
}

/// The name a line gives, when it is that one.
fn name_in(line: &str) -> Option<&str> {
    line.strip_prefix('[')?.strip_suffix(']')
}

// ---------------------------
//   run
// ---------------------------
/// Carries a plan out: the system asks for the password, and each step is told as it starts. It
/// returns when all is done, which takes a minute or more.
pub fn run(plan: &Plan, step: impl FnMut(&str)) -> Outcome {
    let failed = |problem: String| Outcome {
        ups: String::new(),
        problem,
    };
    let Some(program) = launch::tray_program() else {
        return failed(t("setup.no_program").to_string());
    };
    let mut command = Command::new(ASKS_PASSWORD);
    // Without a window to ask in it would ask in a terminal no one may be looking at.
    command
        .arg("--disable-internal-agent")
        .arg(program)
        .args(plan.words())
        .arg(format!("{LANGUAGE}{}", i18n::language()));
    carry_out(command, step, &plan.command()).unwrap_or_else(|_| failed(tf("setup.cannot_ask", &[&plan.command()])))
}

/// Whether a repair can put NUT back: the guided setup has seen it work here, and kept its files.
pub fn can_repair() -> bool {
    Path::new(GOOD_COPY).is_dir()
}

/// The file of the service that has NUT sleep with the computer, the one systemd goes by; None where
/// it is not on.
pub fn sleep_service() -> Option<&'static str> {
    sleep_service_in(Path::new("/"))
}

/// The same, in a system whose root is that folder.
fn sleep_service_in(root: &Path) -> Option<&'static str> {
    let at = |path: &str| root.join(path.trim_start_matches('/'));
    fs::symlink_metadata(at(SLEEP_LINK)).ok()?;
    [SLEEP_WRITTEN, SLEEP_PACKAGED].into_iter().find(|path| at(path).exists())
}

/// What a repair is going to do, in plain words, to be read before the password is given.
pub fn repair_lines() -> Vec<String> {
    vec![
        tf("repair.will_put_back", &[&nut::conf_dir()]),
        tf("repair.will_replace", &[&BEFORE_REPAIR]),
    ]
}

/// Puts NUT back as the guided setup last saw it work: the system asks for the password, and each
/// step is told as it starts.
pub fn repair(step: impl FnMut(&str)) -> Outcome {
    let by_hand = format!("sudo {} {REPAIR_OPTION}", launch::TRAY_PROGRAM);
    let Some(program) = launch::tray_program() else {
        return Outcome {
            ups: String::new(),
            problem: t("setup.no_program").to_string(),
        };
    };
    let mut command = Command::new(ASKS_PASSWORD);
    command
        .arg("--disable-internal-agent")
        .arg(program)
        .arg(REPAIR_OPTION)
        .arg(format!("{LANGUAGE}{}", i18n::language()));
    carry_out(command, step, &by_hand).unwrap_or_else(|_| Outcome {
        ups: String::new(),
        problem: tf("setup.cannot_ask", &[&by_hand]),
    })
}

/// Runs the command of a setup, and reads what it tells.
fn carry_out(mut command: Command, mut step: impl FnMut(&str), by_hand: &str) -> std::io::Result<Outcome> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut outcome = Outcome::default();
    if let Some(told) = child.stdout.take() {
        for line in BufReader::new(told).lines().map_while(Result::ok) {
            match name_in(&line) {
                Some(name) => outcome.ups = name.to_string(),
                None => step(&line),
            }
        }
    }
    let mut errors = String::new();
    if let Some(mut told) = child.stderr.take() {
        let _ = told.read_to_string(&mut errors);
    }
    let status = child.wait()?;
    outcome.problem = match status.code() {
        Some(0) => String::new(),
        Some(NOT_GIVEN) => t("setup.not_given").to_string(),
        Some(CANNOT_ASK) => tf("setup.cannot_ask", &[&by_hand]),
        _ => last_line(&errors).unwrap_or_else(|| t("setup.stopped").to_string()),
    };
    Ok(outcome)
}

/// The last line with something in it.
pub fn last_line(text: &str) -> Option<String> {
    text.lines().map(str::trim).rfind(|line| !line.is_empty()).map(str::to_string)
}

// ---------------------------
//   look
// ---------------------------
/// Looks for a UPS on the NUT server of another computer: empty when there is one, or what is
/// missing there.
pub fn look(host: &str, port: u16) -> String {
    match nut::fetch(host, port, "") {
        Ok(_) => String::new(),
        // In the words of a NAS, which is what most have: its settings have a switch for this.
        Err(failure) if matches!(failure.cause, Cause::NoServer | Cause::Denied) => tf("setup.no_server", &[&host.trim()]),
        Err(failure) => {
            let there = Config {
                host: host.trim().to_string(),
                port,
                ..Config::default()
            };
            let guide = guide::guide(&failure, &there);
            std::iter::once(guide.title)
                .chain(guide.steps)
                .map(|line| if line.ends_with('.') { line } else { format!("{line}.") })
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

// ---------------------------
//   The settings that follow
// ---------------------------
/// The settings with the limits of a choice in them.
fn with_limits(cfg: &Config, when: When) -> Config {
    Config {
        shutdown_charge: when.charge().unwrap_or(cfg.shutdown_charge),
        shutdown_time: match when {
            When::Time(minutes, _) => minutes,
            When::Charge(_) | When::Low | When::Never => cfg.shutdown_time,
        },
        ..cfg.clone()
    }
}

/// The settings once NUT is set up here. upsmon shuts the computer down, and ups-gui does not do it a
/// second time; ups-gui counts the time, when that is the choice, and is the net under the word of the
/// UPS. Where upsmon did not start, ups-gui does it in its place, at the charge: with no upsmon no
/// order comes, and an almost empty battery is not waited past in any case.
pub fn settings_here(cfg: &Config, plan: &Plan, outcome: &Outcome) -> Config {
    let limits = with_limits(cfg, plan.when);
    Config {
        host: LOCAL_HOST.to_string(),
        port: UPSD_PORT,
        ups: outcome.ups.clone(),
        shutdown: match plan.when {
            When::Charge(_) if !outcome.problem.is_empty() => ShutdownWhen::Charge,
            When::Low => ShutdownWhen::Charge,
            When::Time(..) => ShutdownWhen::Time,
            When::Charge(_) | When::Never => ShutdownWhen::Never,
        },
        shutdown_charge: match plan.when {
            When::Low => net_charge(&plan.device),
            _ => limits.shutdown_charge,
        },
        ..limits
    }
    .checked()
}

/// The charge this computer shuts down at once those settings are saved, for the trial at the end:
/// that of the choice, or that of the net.
pub fn charge_after(cfg: &Config, when: When) -> Option<u8> {
    when.charge()
        .or_else(|| (cfg.shutdown == ShutdownWhen::Charge).then_some(cfg.shutdown_charge))
}

/// What to say of a setup whose UPS works, and with NUT not doing what it was asked of the shutdown.
pub fn partly_note(when: When, problem: &str) -> String {
    let key = match when {
        When::Charge(_) | When::Time(..) | When::Low => "setup.partly_note",
        When::Never => "setup.still_shuts_down",
    };
    let problem = format!("{}.", problem.trim_end_matches('.'));
    tf(key, &[&problem])
}

/// The settings for a UPS of another computer, where ups-gui does the shutdown: upsmon would
/// need a password of that server.
pub fn settings_there(cfg: &Config, host: &str, port: u16, when: When) -> Config {
    Config {
        host: host.trim().to_string(),
        port,
        ups: String::new(),
        shutdown: match when {
            When::Charge(_) => ShutdownWhen::Charge,
            When::Time(..) => ShutdownWhen::Time,
            When::Low => ShutdownWhen::Fsd,
            When::Never => ShutdownWhen::Never,
        },
        ..with_limits(cfg, when)
    }
    .checked()
}

// ---------------------------
//   Proof
// ---------------------------
/// Where the trial at the end is: the plug of the UPS is pulled for a moment, and put back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Proof {
    /// The battery is too low for it.
    #[default]
    Charging,
    /// The plug is to be pulled.
    Ready,
    /// The UPS is of another computer, and that one went silent when the plug was to be pulled: what
    /// is between the two went off.
    Deaf,
    /// The power is out: the plug is to be put back.
    Out,
    /// The power is back: everything works.
    Done,
}

// ---------------------------
//   Proof impl
// ---------------------------
impl Proof {
    /// Where the trial is after a reading, with the charge the computer shuts down at.
    #[must_use]
    pub fn next(self, level: Level, charge: Option<u8>, limit: Option<u8>) -> Self {
        let on_battery = matches!(level, Level::OnBattery | Level::LowBattery);
        match self {
            Self::Done => Self::Done,
            _ if on_battery => Self::Out,
            Self::Out if level == Level::Online => Self::Done,
            Self::Out => Self::Out,
            // A trial must not end in a true shutdown.
            Self::Charging | Self::Ready | Self::Deaf => {
                let least = limit.unwrap_or(USUAL_CHARGE).saturating_add(TRIAL_MARGIN).min(95);
                if charge.is_none_or(|charge| charge >= least) {
                    Self::Ready
                } else {
                    Self::Charging
                }
            }
        }
    }

    /// Where the trial is after a reading that did not come; `there` is whether the UPS is of another
    /// computer.
    #[must_use]
    pub fn unheard(self, there: bool) -> Self {
        match self {
            Self::Ready if there => Self::Deaf,
            proof => proof,
        }
    }

    /// What to check before the trial.
    pub fn note(there: bool) -> &'static str {
        t(if there { "setup.proof_note_there" } else { "setup.proof_note" })
    }

    /// The name the windows know it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Charging => "charging",
            Self::Ready => "ready",
            Self::Deaf => "deaf",
            Self::Out => "out",
            Self::Done => "done",
        }
    }

    /// What to do, or what was seen.
    pub fn text(self) -> &'static str {
        match self {
            Self::Charging => t("setup.proof_charging"),
            Self::Ready => t("setup.proof_ready"),
            Self::Deaf => t("setup.proof_deaf"),
            Self::Out => t("setup.proof_out"),
            Self::Done => t("setup.proof_done"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeUpsd, HOST};

    /// The plan for a UPS on nutdrv_qx.
    fn plan(charge: Option<u8>) -> Plan {
        Plan {
            device: Device::of("0665:5161").unwrap(),
            when: charge.map_or(When::Never, When::Charge),
        }
    }

    #[test]
    fn nut_sleeps_with_the_computer_where_the_service_is_on() {
        let root = std::env::temp_dir().join(format!("ups-gui-sleep-test-{}", std::process::id()));
        let at = |path: &str| root.join(path.trim_start_matches('/'));
        for path in [SLEEP_PACKAGED, SLEEP_LINK] {
            fs::create_dir_all(at(path).parent().unwrap()).unwrap();
        }
        // The packages bring it turned off.
        fs::write(at(SLEEP_PACKAGED), "").unwrap();
        assert_eq!(sleep_service_in(&root), None);
        // The link counts by its name, wherever it leads: systemd goes by that too.
        std::os::unix::fs::symlink("/nowhere", at(SLEEP_LINK)).unwrap();
        assert_eq!(sleep_service_in(&root), Some(SLEEP_PACKAGED));
        // One in /etc comes first.
        fs::write(at(SLEEP_WRITTEN), "").unwrap();
        assert_eq!(sleep_service_in(&root), Some(SLEEP_WRITTEN));
        // Of a package that is gone only the link is left.
        fs::remove_file(at(SLEEP_WRITTEN)).unwrap();
        fs::remove_file(at(SLEEP_PACKAGED)).unwrap();
        assert_eq!(sleep_service_in(&root), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_plan_is_read_back_from_its_words_and_from_nothing_else() {
        let low = Plan {
            when: When::Low,
            ..plan(None)
        };
        assert_eq!(low.command(), "sudo ups-gui --setup-nut 0665:5161 low");
        for plan in [plan(None), plan(Some(30)), low] {
            assert_eq!(Plan::from_words(&plan.words()[1..]), Some(plan));
        }
        assert_eq!(plan(Some(30)).command(), "sudo ups-gui --setup-nut 0665:5161 charge=30");
        // Of a time NUT has only the charge that goes with it.
        let after = Plan {
            when: When::Time(10, 30),
            ..plan(None)
        };
        assert_eq!(after.command(), plan(Some(30)).command());
        for words in [
            "",
            "0627:0001",
            "0665:5161 charge=",
            "0665:5161 charge=99",
            "0665:5161 charge=30 more",
            "0665:5161 30",
            "0665:5161 low charge=30",
            "0665:5161 never",
            "x;reboot",
        ] {
            let words: Vec<String> = words.split(' ').map(str::to_string).collect();
            assert_eq!(Plan::from_words(&words), None, "{words:?}");
        }
        assert_eq!(Plan::from_words(&[]), None);
        // The language is no part of the plan.
        let words = ["0665:5161".to_string(), "lang=it".to_string()];
        assert_eq!(Plan::from_words(&words), None);
        assert_eq!(Plan::from_words(speak(&words)), Some(plan(None)));
        assert_eq!(speak(&words[..1]), &words[..1]);
    }

    #[test]
    fn what_will_be_done_is_said_first() {
        let lines = plan(Some(30)).lines_for(false, "/etc/nut");
        assert_eq!(lines.len(), 5);
        assert!(lines[0].starts_with("Install NUT"));
        assert!(lines[4].contains("Repair NUT") && lines[4].contains(GOOD_COPY));
        assert!(lines[1].contains("/etc/nut") && lines[1].contains("copy"));
        assert!(lines[3].contains("30\u{a0}%"));
        let lines = plan(None).lines_for(true, "/etc/ups");
        assert_eq!(lines.len(), 4);
        assert!(lines[2].contains("not shut"));
        let device = plan(None).device;
        let lines = When::Time(10, 30).lines(&device);
        assert!(lines[0].contains("10 min") && lines[1].contains("30\u{a0}%"), "{lines:?}");
        let lines = When::Low.lines(&device);
        assert!(
            lines[0].contains("almost empty (FSD)") && lines[1].contains("25\u{a0}%"),
            "{lines:?}"
        );
    }

    #[test]
    fn the_choice_offered_is_the_one_there_already() {
        let device = plan(None).device;
        let first = Config::default();
        let other = Device::of("051d:0002").unwrap();
        let offered = |cfg: &Config, device, now| When::offered(cfg, device, now, false);
        assert_eq!(offered(&first, Some(&device), None), When::Charge(50));
        assert_eq!(offered(&first, Some(&other), None), When::Charge(30));
        assert_eq!(offered(&first, None, None), When::Charge(30));
        // Run again: what NUT goes by, on this computer alone.
        let nut = Some(NutLimit::Charge(20));
        assert_eq!(offered(&first, Some(&device), nut), When::Charge(20));
        assert_eq!(offered(&first, Some(&device), Some(NutLimit::Low)), When::Low);
        assert_eq!(offered(&first, Some(&device), Some(NutLimit::Runtime(300))), When::Charge(50));
        // Whatever the choice, the number beside it is one to choose.
        assert_eq!(When::offered_charge(&first, Some(&device), Some(NutLimit::Low)), 50);
        assert_eq!(When::offered_charge(&first, Some(&device), nut), 20);
        assert_eq!(offered(&first, None, nut), When::Charge(30));
        // What ups-gui does.
        let with = |shutdown| Config {
            shutdown,
            shutdown_charge: 40,
            shutdown_time: 7,
            ..Config::default()
        };
        assert_eq!(offered(&with(ShutdownWhen::Charge), Some(&device), None), When::Charge(40));
        assert_eq!(offered(&with(ShutdownWhen::Time), Some(&device), nut), When::Time(7, 20));
        // The net does not hide the choice it is under.
        assert_eq!(
            offered(&with(ShutdownWhen::Charge), Some(&device), Some(NutLimit::Low)),
            When::Low
        );
        assert_eq!(offered(&with(ShutdownWhen::Fsd), None, nut), When::Low);
        assert_eq!(offered(&with(ShutdownWhen::Fsd), Some(&device), nut), When::Charge(20));
        // Off, for who opened it to change that.
        assert_eq!(When::offered(&first, Some(&device), None, true), When::Never);
        assert_eq!(When::offered(&first, Some(&device), nut, true), When::Charge(20));
    }

    #[test]
    fn a_choice_is_found_by_its_name() {
        for when in [When::Charge(30), When::Time(10, 30), When::Low, When::Never] {
            assert_eq!(When::named(when.name(), 30, 10), Some(when));
        }
        assert_eq!(When::named("", 30, 10), None);
    }

    #[test]
    fn the_steps_the_name_and_the_problem_are_read_from_the_setup() {
        let run = |script: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            let mut steps = Vec::new();
            let outcome = carry_out(command, |step| steps.push(step.to_string()), "by hand").unwrap();
            (steps, outcome.ups, outcome.problem)
        };
        let (steps, ups, problem) = run("echo one; echo '[ups]'; echo two");
        assert_eq!(
            (steps.join(" ").as_str(), ups.as_str(), problem.as_str()),
            ("one two", "ups", "")
        );
        let (_, ups, problem) = run("echo '[ups]'; echo noise >&2; echo 'no service' >&2; echo >&2; exit 1");
        assert_eq!((ups.as_str(), problem.as_str()), ("ups", "no service"));
        assert!(run("exit 126").2.contains("password"));
        assert!(run("exit 127").2.contains("by hand"));
        assert_eq!(run("exit 1").2, t("setup.stopped"));
    }

    #[test]
    fn a_server_is_looked_at_before_it_is_taken() {
        let mut fake = FakeUpsd::with_ups("nas");
        let port = fake.port();
        assert_eq!(look(HOST, port), "");
        fake.fail(Some("DATA-STALE"));
        assert!(look(HOST, port).contains("driver of the UPS does not answer. "));
        fake.stop();
        assert!(look(HOST, port).starts_with("127.0.0.1 does not answer"));
    }

    #[test]
    fn the_shutdown_is_done_once_and_by_who_can() {
        let before = Config {
            host: "nas".into(),
            shutdown: ShutdownWhen::Time,
            ..Config::default()
        };
        let mut outcome = Outcome {
            ups: "ups".into(),
            problem: String::new(),
        };
        let cfg = settings_here(&before, &plan(Some(40)), &outcome);
        assert!(cfg.is_local());
        assert_eq!(
            (cfg.ups.as_str(), cfg.shutdown, cfg.shutdown_charge),
            ("ups", ShutdownWhen::Never, 40)
        );
        // upsmon did not start.
        outcome.problem = "no service".into();
        let cfg = settings_here(&before, &plan(Some(40)), &outcome);
        assert_eq!(cfg.shutdown, ShutdownWhen::Charge);
        assert_eq!(settings_here(&before, &plan(None), &outcome).shutdown, ShutdownWhen::Never);
        assert!(partly_note(When::Charge(40), "no service").contains("no service. Until then ups-gui does it"));
        assert!(partly_note(When::Never, "no service").starts_with("NUT still shuts"));

        let cfg = settings_there(&before, " nas.lan ", 3493, When::Charge(25));
        assert_eq!(
            (cfg.host.as_str(), cfg.shutdown, cfg.shutdown_charge),
            ("nas.lan", ShutdownWhen::Charge, 25)
        );
        assert_eq!(
            settings_there(&before, "nas", 3493, When::Never).shutdown,
            ShutdownWhen::Never
        );

        // At the word of the UPS: NUT's order, or ups-gui where upsmon did not start to give it.
        let low = Plan {
            when: When::Low,
            ..plan(None)
        };
        assert_eq!(settings_here(&before, &low, &outcome).shutdown, ShutdownWhen::Charge);
        assert!(partly_note(When::Low, "no service").contains("Until then ups-gui does it"));
        outcome.problem.clear();
        // The word may never come: ups-gui has a charge of its own, higher where it is a guess.
        let net = |plan: &Plan| {
            let cfg = settings_here(&before, plan, &Outcome::default());
            (cfg.shutdown, cfg.shutdown_charge, charge_after(&cfg, plan.when))
        };
        assert_eq!(net(&low), (ShutdownWhen::Charge, 25, Some(25)));
        let apc = Plan {
            device: Device::of("051d:0002").unwrap(),
            when: When::Low,
        };
        assert_eq!(net(&apc), (ShutdownWhen::Charge, 15, Some(15)));
        assert_eq!(charge_after(&Config::default(), When::Never), None);
        assert_eq!(settings_there(&before, "nas", 3493, When::Low).shutdown, ShutdownWhen::Fsd);

        // ups-gui counts the time, wherever the UPS is, and NUT keeps the charge.
        let after = Plan {
            when: When::Time(7, 30),
            ..plan(None)
        };
        for cfg in [
            settings_here(&before, &after, &Outcome::default()),
            settings_there(&before, "nas", 3493, after.when),
        ] {
            assert_eq!(
                (cfg.shutdown, cfg.shutdown_time, cfg.shutdown_charge),
                (ShutdownWhen::Time, 7, 30)
            );
        }
    }

    #[test]
    fn the_trial_waits_for_the_plug_and_for_a_charged_battery() {
        let mut proof = Proof::default().next(Level::Online, Some(60), Some(50));
        assert_eq!(proof, Proof::Charging);
        for (level, charge, then) in [
            (Level::Online, 70, Proof::Ready),
            (Level::Unknown, 70, Proof::Ready),
            (Level::OnBattery, 65, Proof::Out),
            (Level::Unknown, 65, Proof::Out),
            (Level::LowBattery, 65, Proof::Out),
            (Level::Online, 60, Proof::Done),
            (Level::OnBattery, 60, Proof::Done),
        ] {
            proof = proof.next(level, Some(charge), Some(50));
            assert_eq!(proof, then);
        }
        assert_eq!(Proof::default().next(Level::Online, None, None), Proof::Ready);
        // The router between the two computers went off with the plug; then it is back.
        assert_eq!(Proof::Ready.unheard(true), Proof::Deaf);
        assert_eq!(Proof::Deaf.next(Level::Online, None, None), Proof::Ready);
        assert_eq!(Proof::Deaf.next(Level::OnBattery, None, None), Proof::Out);
        assert_eq!(Proof::Ready.unheard(false), Proof::Ready);
        for proof in [Proof::Charging, Proof::Out, Proof::Done] {
            assert_eq!(proof.unheard(true), proof);
        }
        assert_eq!(Proof::default().next(Level::Online, Some(100), Some(95)), Proof::Ready);
    }
}
