//! `ups-gui --setup-nut`: sets NUT up for a UPS plugged in by USB, as root. The windows start it
//! through pkexec, and it can be run with sudo.
//!
//! It takes the ids of a UPS NUT knows, a charge and a language, and nothing else: no path, no name and no
//! text of the user who asks ever reaches a file or a command of root. It tells each step on the
//! standard output, and the name it gave the UPS as `[name]`. When the UPS does not answer in the
//! end, the files of NUT are put back as they were. Once it answers, the service of the package that
//! stops its driver and upsmon while the computer sleeps, and starts them again when it wakes up, is
//! turned on. Once all is done, the files of NUT are kept as they are, for `--repair-nut` to put back.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{chown, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use ups_gui_core::config::{Config, ShutdownWhen, LOCAL_HOST};
use ups_gui_core::i18n::{t, tf};
use ups_gui_core::launch;
use ups_gui_core::nut::{self, Level};
use ups_gui_core::setup::{self, Plan, When};
use ups_gui_core::upsmon;
use ups_gui_core::usb::{self, Device};

/// The name given to the UPS; with a number after it when it is taken.
const NAME: &str = "ups";

/// What the copy of a file, as it was before the first change, has at the end of its name.
const BEFORE: &str = ".before-ups-gui";

/// The group of the files of NUT, which may hold passwords: root writes, NUT reads, no one else. On
/// openSUSE it is the second.
const GROUPS: [&str; 2] = ["nut", "upsd"];

/// The driver of a UPS that is an example to change: the NUT of openSUSE has one in its files, and has
/// upsmon watch it.
const NO_DRIVER: &str = "undefined";

/// The folder openSUSE has the programs of NUT talk to one another in. Its SELinux takes it for any folder
/// of /var/lib, where NUT may not write: no driver starts.
const REFUSED_DIR: &str = "/var/lib/ups";

/// What SELinux calls a folder of /var/lib that it knows nothing of.
const ANY_FOLDER: &str = ":var_lib_t:";

/// The folder SELinux lets NUT use for that, as other distributions do.
const STATE_DIR: &str = "/run/nut";

/// The setting that leads the programs of NUT there: their services read it from nut.conf.
const STATE_SETTING: &str = "NUT_STATEPATH=";

/// The file that has systemd make that folder at each start of the computer.
const STATE_DIR_FILE: &str = "/etc/tmpfiles.d/ups-gui-nut.conf";

/// How long the UPS is waited for: some drivers take half a minute to know it.
const ANSWER: Duration = Duration::from_secs(75);

/// How long upsmon has to log in to it.
const LOGIN: Duration = Duration::from_secs(20);

/// How long upsmon has to be gone once it is stopped.
const GOING: Duration = Duration::from_secs(5);

/// The folders the programs of the system are in.
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The services of NUT to start with the computer, by the names its versions gave them. One that
/// is not there is passed over.
const UNITS: [&str; 5] = [
    "nut-driver-enumerator.service",
    "nut-driver-enumerator.path",
    "nut-driver.target",
    "nut-server.service",
    "nut.target",
];

/// The services of NUT that fail, again and again, where they start with nothing to go by yet.
const NEED_SETTINGS: [&str; 2] = ["nut-server.service", "nut-monitor.service"];

/// Where systemd has what is to last up to the next start of the computer, and no longer.
const UP_TO_RESTART: &str = "/run/systemd/system";

/// The service that has NUT sleep with the computer, as the packages install it.
const SLEEP_SERVICE: &str = include_str!("../../packaging/linux/ups-gui-nut-sleep.service");

/// What that service starts with where ups-gui itself wrote it. One in the same place that starts
/// with anything else is of who looks after this computer.
const WRITTEN_BY_US: &str = "# Written by ups-gui";

/// How long another program that is installing something is waited for, in seconds: often it is the
/// desktop, with its updates in the background. apt-get has it among its words, dnf waits by itself.
const BUSY: u64 = 120;

/// What pacman has there while it works, and does not wait for.
const PACMAN_LOCK: &str = "/var/lib/pacman/db.lck";

/// How each distribution installs NUT: its program, what brings its lists up to date where that
/// can be done by itself, and what installs.
const INSTALLERS: [(&str, &[&str], &[&str]); 4] = [
    (
        "apt-get",
        &["-o", "DPkg::Lock::Timeout=120", "update"],
        &["-o", "DPkg::Lock::Timeout=120", "install", "-y", "nut-server", "nut-client"],
    ),
    // New lists with old packages are an update by half, which Arch Linux does not support.
    ("pacman", &[], &["-S", "--noconfirm", "--needed", "nut"]),
    // Before dnf, which openSUSE has too, for who wants it.
    (
        "zypper",
        &["--non-interactive", "refresh"],
        &["--non-interactive", "install", "nut"],
    ),
    // upsmon comes with the second, which the first only recommends.
    ("dnf", &[], &["install", "-y", "nut", "nut-client"]),
];

// ---------------------------
//   run
// ---------------------------
/// Carries out the plan of those words.
pub fn run(words: &[String]) -> ExitCode {
    let Some(plan) = Plan::from_words(setup::speak(words)) else {
        eprintln!("ups-gui: {}", t("setup.usage"));
        return ExitCode::from(2);
    };
    finish(carry_out(&plan))
}

/// Ends a setup or a repair, and tells how it went. What is said to work is to be there also when the power
/// goes away in this very minute, as for who pulls the plug to try it with a battery that is old: it is
/// said once the disk has it all.
fn finish(done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => {
            attempt("sync", &["--file-system", "/etc", "/var/lib"]);
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

/// Tells a step, at once: who reads it is another program. When that one is gone, as with its
/// window closed, the setup goes on to its end all the same.
fn say(step: &str) {
    let mut out = io::stdout();
    let _ = writeln!(out, "{step}").and_then(|()| out.flush());
}

/// Whether this runs as root on a system with systemd; the error says how to run that command.
fn may_run(command: &str) -> Result<(), String> {
    if !fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0) {
        return Err(tf("setup.root", &[&command]));
    }
    if !Path::new(UP_TO_RESTART).is_dir() {
        return Err(t("setup.systemd").to_string());
    }
    Ok(())
}

/// Every step, in order; the error is for the user.
fn carry_out(plan: &Plan) -> Result<(), String> {
    may_run(&plan.command())?;
    // With the name it gives itself, which is only shown.
    let device = usb::connected()
        .into_iter()
        .find(|device| device.id == plan.device.id)
        .ok_or_else(|| tf("setup.not_plugged", &[&plan.device.name]))?;
    if !nut::upsd_installed() {
        say(t("setup.step_install"));
        install()?;
    }

    say(t("setup.step_write"));
    let mut files = Files::new(Path::new(nut::conf_dir()));
    let name = match write(&mut files, &device) {
        Ok(name) => name,
        Err(e) => {
            files.undo();
            return Err(tf("setup.not_written", &[&e]));
        }
    };

    say(t("setup.step_start"));
    start(&device, &name);

    say(t("setup.step_answer"));
    if !answers(&name) {
        if files.undo() {
            leave(&name);
        }
        return Err(tf("setup.no_answer", &[&device.name]));
    }
    say(&setup::name_line(&name));
    // The UPS answers without it, now: whatever keeps it from being written is not worth the rest.
    let _ = through_sleep();

    let (shutdown, charge) = match plan.when {
        When::Charge(charge) | When::Time(_, charge) => (ShutdownWhen::Charge, charge),
        When::Low => (ShutdownWhen::Fsd, Config::default().shutdown_charge),
        When::Never => (ShutdownWhen::Never, 0),
    };
    let done = if shutdown == ShutdownWhen::Never {
        leave_on(&files.read("upsmon.conf").ok().flatten().unwrap_or_default())
    } else {
        say(t("setup.step_shutdown"));
        have_nut_shut_down(&Config {
            ups: name.clone(),
            shutdown,
            shutdown_charge: charge,
            ..Config::default()
        })
    };
    if done.is_ok() {
        // What works now is what a repair puts back. Without the copy there is only no repair.
        let upsmon = shutdown != ShutdownWhen::Never;
        let _ = keep(&files.dir, Path::new(setup::GOOD_COPY), Some(&Setup { ups: &name, upsmon }));
    }
    done
}

// ---------------------------
//   repair
// ---------------------------
/// Puts NUT back as the guided setup last saw it work. The words are the language alone.
pub fn repair(words: &[String]) -> ExitCode {
    if !setup::speak(words).is_empty() {
        eprintln!("ups-gui: {}", t("repair.usage"));
        return ExitCode::from(2);
    }
    finish(put_back())
}

/// Every step of a repair, in order; the error is for the user.
fn put_back() -> Result<(), String> {
    may_run(&format!("sudo {} {}", launch::TRAY_PROGRAM, setup::REPAIR_OPTION))?;
    let good = Path::new(setup::GOOD_COPY);
    let name = fs::read_to_string(good.join(UPS_NAME))
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| plain(name))
        .ok_or_else(|| t("repair.no_copy").to_string())?;
    let conf = Path::new(nut::conf_dir());

    // Asked again after a repair that found no UPS, the files are those put back already: the copy
    // there is has what was there before, and this must not take its place.
    let before = Path::new(setup::BEFORE_REPAIR);
    if !before.is_dir() || !as_kept(conf, good) {
        say(t("repair.step_keep"));
        keep(conf, before, None).map_err(|e| tf("repair.not_kept", &[&e]))?;
    }

    say(t("repair.step_put_back"));
    for file in setup::NUT_FILES {
        let kept = good.join(file);
        if kept.is_file() {
            copy(&kept, &conf.join(file)).map_err(|e| tf("repair.not_put_back", &[&file, &e]))?;
        }
    }

    // Beside the files of NUT this needs one of systemd, which may be gone too. The answer of the UPS tells.
    let _ = leave_refused_folder(&mut Files::new(conf));

    say(t("setup.step_start"));
    forget_failures();
    for unit in UNITS {
        attempt("systemctl", &["enable", "--quiet", unit]);
    }
    // Every driver, the one that stopped answering among them.
    if one_per_ups() {
        attempt("systemctl", &["restart", "nut-driver-enumerator.service"]);
        attempt("systemctl", &["restart", "--no-block", "nut-driver.target"]);
        attempt("systemctl", &["restart", "--no-block", &format!("nut-driver@{name}.service")]);
    } else {
        attempt("systemctl", &["restart", "--no-block", "nut-driver.service"]);
    }
    attempt("systemctl", &["restart", "--no-block", "nut-server.service"]);
    let upsmon_conf = fs::read_to_string(conf.join("upsmon.conf")).unwrap_or_default();
    let mut upsmon = false;
    if watched_by_us(&upsmon_conf).is_some() {
        // Its files are there also where the user chose to leave the computer on, with upsmon turned
        // off: a repair turns on no shutdown that was not asked for. One at work reads them again.
        if had_shutdown(good) {
            attempt("systemctl", &["enable", "--quiet", "nut-monitor.service"]);
        }
        upsmon = attempt("systemctl", &["is-enabled", "--quiet", "nut-monitor.service"]);
        if upsmon {
            attempt("systemctl", &["restart", "--no-block", "nut-monitor.service"]);
        }
    }
    let _ = through_sleep();

    say(t("setup.step_answer"));
    if !answers(&name) {
        return Err(tf("repair.no_answer", &[&setup::BEFORE_REPAIR]));
    }
    say(&setup::name_line(&name));
    // Where it was to shut this computer down, that it runs is not enough: it may be refused.
    if upsmon && had_shutdown(good) && !watches(&name) {
        return Err(t("shutdown.not_watched").to_string());
    }
    Ok(())
}

/// The file of a kept copy with the name of the UPS in it.
const UPS_NAME: &str = "ups-name";

/// The file of a kept copy that says whether upsmon was to shut this computer down: "on" or "off".
const UPSMON: &str = "upsmon";

/// What a kept copy says of the setup it is of, beside the files of NUT.
struct Setup<'a> {
    /// The name of the UPS.
    ups: &'a str,
    /// Whether upsmon was to shut this computer down.
    upsmon: bool,
}

/// Whether upsmon was to shut this computer down when a copy was kept. One of ups-gui 0.5.0 does not
/// say, and is taken as if it was not.
fn had_shutdown(copy: &Path) -> bool {
    fs::read_to_string(copy.join(UPSMON)).is_ok_and(|kept| kept.trim() == "on")
}

/// Whether a name of a UPS is plain enough for a command of root: letters, digits, dots, dashes and
/// underscores.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Keeps a copy of the files of NUT of a folder in another, for root alone, in the place of the copy
/// that was there; with what there is to say of the setup, when it is of one.
fn keep(conf: &Path, to: &Path, of: Option<&Setup>) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        // The windows look whether the copy is there; what is in it is for root alone.
        fs::create_dir_all(parent)?;
        rights(parent, 0o755)?;
    }
    // Made whole beside it, then put in its place: never half a copy.
    let new = to.with_extension("new");
    let _ = fs::remove_dir_all(&new);
    fs::DirBuilder::new().mode(0o700).create(&new)?;
    for file in setup::NUT_FILES {
        let from = conf.join(file);
        if from.is_file() {
            copy(&from, &new.join(file))?;
        }
    }
    if let Some(setup) = of {
        fs::write(new.join(UPS_NAME), format!("{}\n", setup.ups))?;
        fs::write(new.join(UPSMON), if setup.upsmon { "on\n" } else { "off\n" })?;
    }
    let _ = fs::remove_dir_all(to);
    fs::rename(&new, to)
}

/// Gives a file or a folder its rights, whatever those a new one is given by who asks: pkexec and sudo
/// go on with their mask, and with a strict one NUT could not read its own files.
fn rights(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Whether the files of NUT of a folder are those of a kept copy: to put them back changes nothing.
fn as_kept(conf: &Path, copy: &Path) -> bool {
    let held = |dir: &Path, file: &str| fs::read(dir.join(file)).ok();
    setup::NUT_FILES
        .iter()
        .filter_map(|file| Some((held(copy, file)?, held(conf, file))))
        .all(|(kept, now)| now == Some(kept))
}

/// Copies a file with its owner and its rights.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    let owner = fs::metadata(from)?;
    chown(to, Some(owner.uid()), Some(owner.gid()))
}

// ---------------------------
//   The programs of the system
// ---------------------------
/// A program of the system, with nothing of who asks but the language.
fn program(name: &str, args: &[&str]) -> Command {
    let mut command = Command::new(name);
    command.args(args).env("PATH", PATH).stdin(Stdio::null());
    command
}

/// Runs a program to its end: whether it went well, and the last thing it complained of.
fn outcome(command: &mut Command) -> Result<(), String> {
    match command.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            Err(setup::last_line(&String::from_utf8_lossy(&output.stderr)).unwrap_or_else(|| output.status.to_string()))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Runs a program whose failure is told by what comes after it.
fn attempt(name: &str, args: &[&str]) -> bool {
    outcome(&mut program(name, args)).is_ok()
}

/// Installs NUT with the program of this distribution.
fn install() -> Result<(), String> {
    let found = INSTALLERS
        .iter()
        .find(|(name, _, _)| std::env::split_paths(PATH).any(|dir| dir.join(name).is_file()));
    let Some((name, update, install)) = found else {
        return Err(t("setup.no_installer").to_string());
    };
    let run = |args: &[&str]| {
        let mut command = program(name, args);
        command.env("DEBIAN_FRONTEND", "noninteractive");
        // The one of zypper.
        outcome(command.env("ZYPP_LOCK_TIMEOUT", BUSY.to_string()))
    };
    if *name == "pacman" {
        let until = Instant::now() + Duration::from_secs(BUSY);
        while Path::new(PACMAN_LOCK).exists() && Instant::now() < until {
            thread::sleep(Duration::from_secs(1));
        }
    }
    if *name == "apt-get" {
        hold_back();
    }
    let mut done = run(install);
    if done.is_err() && !update.is_empty() {
        // Lists never read, or too old.
        done = run(update).and_then(|()| run(install));
    }
    let_go();
    if *name == "zypper" && nut::upsd_installed() {
        // It ends with a number of its own also where all went well, to say that something is to be
        // started again.
        return Ok(());
    }
    done.map_err(|e| tf("setup.not_installed", &[&e]))
}

/// Keeps the server of NUT and upsmon from starting while they are installed. The packages of Debian and
/// Ubuntu start them at once, with no settings yet: they fail until systemd refuses to start them, and
/// with the NUT of Ubuntu 26.04 the installation hangs for three minutes, since what looks after the
/// drivers waits for a server that waits for it. One that is there already, as upsmon where this
/// computer is the client of another, goes on as it is.
fn hold_back() {
    let new = NEED_SETTINGS.into_iter().filter(|unit| !attempt("systemctl", &["cat", unit]));
    attempt(
        "systemctl",
        &["mask", "--runtime", "--quiet"].into_iter().chain(new).collect::<Vec<_>>(),
    );
}

/// Lets go of what was held back, by this installation or by one that was cut short: they are on or
/// off again as their packages have them, and may start.
fn let_go() {
    let held = NEED_SETTINGS
        .into_iter()
        .filter(|unit| Path::new(UP_TO_RESTART).join(unit).is_symlink());
    let held: Vec<&str> = held.collect();
    if !held.is_empty() {
        attempt("systemctl", &[&["unmask", "--runtime", "--quiet"], &held[..]].concat());
        attempt("systemctl", &[&["preset", "--quiet"], &held[..]].concat());
    }
}

/// Has systemd forget that they failed, as they do where NUT is installed and was never set up: it
/// refuses to start one that failed five times in ten seconds.
fn forget_failures() {
    attempt("systemctl", &[&["reset-failed"], &NEED_SETTINGS[..]].concat());
}

/// Starts NUT, now and with the computer, for a UPS of that name.
fn start(device: &Device, name: &str) {
    // The rules of NUT give it the UPS when this is plugged in: it already is.
    if let Some((vendor, product)) = device.id.split_once(':') {
        attempt("udevadm", &["control", "--reload"]);
        attempt(
            "udevadm",
            &[
                "trigger",
                "--action=add",
                "--subsystem-match=usb",
                &format!("--attr-match=idVendor={vendor}"),
                &format!("--attr-match=idProduct={product}"),
            ],
        );
        attempt("udevadm", &["settle", "--timeout=10"]);
    }
    let_go();
    forget_failures();
    for unit in UNITS {
        attempt("systemctl", &["enable", "--quiet", unit]);
    }
    // Not waited for: a driver that does not find its UPS tries for a minute and a half.
    if one_per_ups() {
        attempt("systemctl", &["restart", "nut-driver-enumerator.service"]);
        attempt("systemctl", &["restart", "--no-block", &format!("nut-driver@{name}.service")]);
    } else {
        attempt("systemctl", &["restart", "--no-block", "nut-driver.service"]);
    }
    attempt("systemctl", &["restart", "--no-block", "nut-server.service"]);
}

/// Whether this NUT starts the driver of each UPS with a service of its own.
fn one_per_ups() -> bool {
    attempt("systemctl", &["cat", "nut-driver@.service"])
}

/// Has systemd stop the driver of the UPS and upsmon before the computer sleeps, and start them again
/// when it wakes up.
fn through_sleep() -> io::Result<()> {
    let written = Path::new(setup::SLEEP_WRITTEN);
    if settle_sleep_service(Path::new(setup::SLEEP_PACKAGED), written)? {
        attempt("systemctl", &["daemon-reload"]);
    }
    let name = written.file_name().unwrap_or_default().to_string_lossy();
    // Turned off and on again, so that what turns it on leads to the file that is there now.
    if attempt("systemctl", &["reenable", "--quiet", &name]) {
        Ok(())
    } else {
        Err(io::Error::other("systemctl reenable"))
    }
}

/// Sees to the file of that service, and returns whether it changed anything.
///
/// It is the one of the package, which an update replaces: one that ups-gui wrote in /etc, as it always
/// did up to 0.5.1, would hide it, and goes. Where no package has brought it, as for who built ups-gui by
/// hand, it is written there. One of someone else stays as it is.
fn settle_sleep_service(packaged: &Path, written: &Path) -> io::Result<bool> {
    let there = fs::read_to_string(written).ok();
    if there.as_ref().is_some_and(|text| !text.starts_with(WRITTEN_BY_US)) {
        return Ok(false);
    }
    if packaged.exists() {
        return there.map_or(Ok(false), |_| fs::remove_file(written).map(|()| true));
    }
    let text = format!("{WRITTEN_BY_US}, since no package had brought it.\n{SLEEP_SERVICE}");
    if there.as_ref() == Some(&text) {
        return Ok(false);
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(written)?;
    file.write_all(text.as_bytes())?;
    rights(written, 0o644)?;
    Ok(true)
}

/// Has NUT go back to the files it had, without the driver of a UPS that did not answer: it would
/// try for ever.
fn leave(name: &str) {
    attempt(
        "systemctl",
        &["disable", "--quiet", "--now", &format!("nut-driver@{name}.service")],
    );
    attempt("systemctl", &["restart", "nut-driver-enumerator.service"]);
    attempt("systemctl", &["restart", "--no-block", "nut-server.service"]);
}

/// Whether the UPS answers through upsd, waiting for it.
fn answers(name: &str) -> bool {
    let until = Instant::now() + ANSWER;
    while Instant::now() < until {
        // A driver that is still getting to know its UPS gives a state with nothing in it.
        if nut::fetch(LOCAL_HOST, setup::UPSD_PORT, name).is_ok_and(|reading| reading.data.level() != Level::Unknown) {
            return true;
        }
        thread::sleep(Duration::from_secs(1));
    }
    false
}

/// Whether upsmon is logged in to the UPS, waiting for it: it tries every few seconds. An upsd that does
/// not tell is no reason to say it is not.
fn watches(name: &str) -> bool {
    let until = Instant::now() + LOGIN;
    while Instant::now() < until {
        if nut::fetch(LOCAL_HOST, setup::UPSD_PORT, name).is_ok_and(|reading| reading.data.watched != Some(false)) {
            return true;
        }
        thread::sleep(Duration::from_secs(1));
    }
    false
}

/// Has upsmon shut this computer down at the limit of those settings, with the script of
/// `--upsmon-setup`.
fn have_nut_shut_down(cfg: &Config) -> Result<(), String> {
    let script = upsmon::script(cfg)?;
    let mut shell = program("sh", &[])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut input) = shell.stdin.take() {
        input.write_all(script.as_bytes()).map_err(|e| e.to_string())?;
    }
    let output = shell.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let told = setup::last_line(&String::from_utf8_lossy(&output.stderr));
    Err(told.unwrap_or_else(|| t("setup.stopped").to_string()))
}

/// Has upsmon, with those settings, not shut this computer down, where a setup before this one had it do
/// so. It is turned off where it has nothing to watch, too: on many systems it comes turned on, and would
/// fail at each start of the computer. The limit stays in ups.conf: with no upsmon it only tells when the
/// battery is low.
fn leave_on(upsmon_conf: &str) -> Result<(), String> {
    let watched = watched_by_us(upsmon_conf);
    if watched == Some(true) {
        say(t("setup.step_stay_on"));
    }
    let ours = watched != Some(false);
    if ours {
        attempt("systemctl", &["disable", "--quiet", "--now", "nut-monitor.service"]);
    }
    // Its processes may be there for an instant more, with the service stopped already.
    let until = Instant::now() + GOING;
    while nut::upsmon_running() {
        if !ours || Instant::now() > until {
            return Err(t(if ours { "setup.upsmon_stays" } else { "setup.upsmon_theirs" }).to_string());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Whether what upsmon watches is all of ups-gui, by the user it logs in as; None when it watches
/// nothing. What someone else had it watch is not for the guided setup to take away.
fn watched_by_us(upsmon_conf: &str) -> Option<bool> {
    let mut users = upsmon_conf
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.first() == Some(&"MONITOR"))
        .map(|words| words.get(3) == Some(&upsmon::USER))
        .peekable();
    users.peek()?;
    Some(users.all(|ours| ours))
}

// ---------------------------
//   Files
// ---------------------------
/// The files of NUT, and how to put them back.
struct Files {
    /// Their folder.
    dir: PathBuf,
    /// Those changed, with what each held; None for one that was not there.
    changed: Vec<(PathBuf, Option<String>)>,
    /// The copies made beside them.
    copies: Vec<PathBuf>,
}

// ---------------------------
//   Files impl
// ---------------------------
impl Files {
    /// The files of a folder, none of them changed.
    fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            changed: Vec::new(),
            copies: Vec::new(),
        }
    }

    /// What a file holds; None when it is not there.
    fn read(&self, name: &str) -> io::Result<Option<String>> {
        match fs::read_to_string(self.dir.join(name)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Writes a file. One that is there keeps its owner and its rights, and the first time a copy
    /// beside it; a new one is for root and NUT alone.
    fn write(&mut self, name: &str, text: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        let before = self.read(name)?;
        if before.is_some() {
            let copy = self.dir.join(format!("{name}{BEFORE}"));
            if !copy.exists() {
                fs::copy(&path, &copy)?;
                let owner = fs::metadata(&path)?;
                chown(&copy, Some(owner.uid()), Some(owner.gid()))?;
                self.copies.push(copy);
            }
        }
        let new = before.is_none();
        self.changed.push((path.clone(), before));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o640)
            .open(&path)?;
        if new {
            chown(&path, None, Some(self.group()?))?;
            rights(&path, 0o640)?;
        }
        file.write_all(text.as_bytes())
    }

    /// The group of NUT; where there is none by that name, the one of the folder.
    fn group(&self) -> io::Result<u32> {
        let groups = fs::read_to_string("/etc/group").unwrap_or_default();
        match GROUPS.iter().find_map(|name| group_in(&groups, name)) {
            Some(id) => Ok(id),
            None => Ok(fs::metadata(&self.dir)?.gid()),
        }
    }

    /// Puts every file back as it was, and takes the copies away; whether there was any to.
    fn undo(&mut self) -> bool {
        let any = !self.changed.is_empty();
        for (path, before) in self.changed.drain(..).rev() {
            let _ = match before {
                Some(text) => fs::write(path, text),
                None => fs::remove_file(path),
            };
        }
        for copy in self.copies.drain(..) {
            let _ = fs::remove_file(copy);
        }
        any
    }
}

/// The number of a group in the list of them.
fn group_in(groups: &str, name: &str) -> Option<u32> {
    groups
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .find(|fields| fields.first() == Some(&name))
        .and_then(|fields| fields.get(2)?.parse().ok())
}

// ---------------------------
//   write
// ---------------------------
/// Puts the UPS in the files of NUT; the answer is its name there.
fn write(files: &mut Files, device: &Device) -> io::Result<String> {
    fs::create_dir_all(&files.dir)?;
    let (ups_conf, examples) = without_examples(&files.read("ups.conf")?.unwrap_or_default());
    if !examples.is_empty() {
        files.write("ups.conf", &ups_conf)?;
    }
    if let Some(upsmon_conf) = files.read("upsmon.conf")? {
        let kept = without_monitors(&upsmon_conf, &examples);
        if kept != upsmon_conf {
            files.write("upsmon.conf", &kept)?;
        }
    }
    let name = if let Some(name) = section_of(&ups_conf, device) {
        name
    } else {
        let (name, text) = with_ups(&ups_conf, device);
        files.write("ups.conf", &text)?;
        name
    };
    let nut_conf = files.read("nut.conf")?.unwrap_or_default();
    if let Some(text) = with_mode(&nut_conf) {
        files.write("nut.conf", &text)?;
    }
    // upsd does not start without them, and what it does with empty ones is what is wanted here:
    // it listens on this computer alone, and has no users.
    for name in ["upsd.conf", "upsd.users"] {
        if files.read(name)?.is_none() {
            files.write(name, "")?;
        }
    }
    leave_refused_folder(files)?;
    Ok(name)
}

// ---------------------------
//   leave_refused_folder
// ---------------------------
/// Has the programs of NUT talk to one another in a folder where SELinux lets them, where it keeps them
/// out of the one they come with.
fn leave_refused_folder(files: &mut Files) -> io::Result<()> {
    let Some(owners) = refused_folder() else {
        return Ok(());
    };
    let nut_conf = files.read("nut.conf")?.unwrap_or_default();
    if let Some(text) = with_state_dir(&nut_conf) {
        files.write("nut.conf", &text)?;
    }
    let path = Path::new(STATE_DIR_FILE);
    let text = format!("# Written by ups-gui: SELinux keeps NUT out of {REFUSED_DIR}.\nd {STATE_DIR} 0770 {owners} - -\n");
    if fs::read_to_string(path).ok().as_ref() != Some(&text) {
        files.changed.push((path.to_path_buf(), fs::read_to_string(path).ok()));
        fs::write(path, text)?;
        rights(path, 0o644)?;
    }
    attempt("systemd-tmpfiles", &["--create", STATE_DIR_FILE]);
    Ok(())
}

/// The user and the group of the folder of NUT, where SELinux keeps NUT out of it; None where NUT can use
/// it, or has another.
fn refused_folder() -> Option<String> {
    let at_work = fs::read_to_string("/sys/fs/selinux/enforce").is_ok_and(|enforce| enforce.trim() == "1");
    if !at_work {
        return None;
    }
    let told = program("stat", &["-c", "%C %U %G", REFUSED_DIR]).output().ok()?;
    owners_of_refused(&String::from_utf8_lossy(&told.stdout)).map(String::from)
}

/// Those two, from the label of the folder, its user and its group.
fn owners_of_refused(told: &str) -> Option<&str> {
    let (label, owners) = told.trim().split_once(' ')?;
    label.contains(ANY_FOLDER).then_some(owners)
}

/// nut.conf with the other folder in it; None when it says which one already.
fn with_state_dir(nut_conf: &str) -> Option<String> {
    if nut_conf.lines().any(|line| line.trim().starts_with(STATE_SETTING)) {
        return None;
    }
    let gap = if nut_conf.is_empty() || nut_conf.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    Some(format!(
        "{nut_conf}{gap}# Written by ups-gui: SELinux keeps NUT out of {REFUSED_DIR}.\n{STATE_SETTING}{STATE_DIR}\n"
    ))
}

/// The name in a line of ups.conf where a section starts.
fn section_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.split(']').next().map(str::trim)
}

/// ups.conf without the UPSes that are an example to change, and their names: the driver of one would
/// be started again and again, for ever.
fn without_examples(ups_conf: &str) -> (String, Vec<String>) {
    let is_example = |settings: &[(String, String)]| settings.iter().any(|(key, value)| key == "driver" && value == NO_DRIVER);
    let examples: Vec<String> = sections(ups_conf)
        .into_iter()
        .filter_map(|(name, settings)| is_example(&settings).then_some(name))
        .collect();
    let mut inside = false;
    let kept = ups_conf.split_inclusive('\n').filter(|line| {
        if let Some(name) = section_name(line) {
            inside = examples.iter().any(|example| example == name);
        }
        // What is said around it stays.
        !inside || line.trim().is_empty() || line.trim().starts_with('#')
    });
    (kept.collect(), examples)
}

/// upsmon.conf without the lines that are of an example: those that have it watch one of those UPSes, of
/// this computer, and those whose password no one has filled in, which openSUSE marks with a @ at each
/// end. With one of these upsmon cannot log in, whatever became of the UPS of the example.
fn without_monitors(upsmon_conf: &str, names: &[String]) -> String {
    let of_example = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().map(|word| word.trim_matches('"')).collect();
        let (Some(&"MONITOR"), Some(ups)) = (words.first(), words.get(1)) else {
            return false;
        };
        let (name, host) = ups.split_once('@').unwrap_or((ups, "localhost"));
        let unfilled = |word: &&str| word.len() > 1 && word.starts_with('@') && word.ends_with('@');
        words.get(4).is_some_and(unfilled) || host == "localhost" && names.iter().any(|example| example == name)
    };
    upsmon_conf.split_inclusive('\n').filter(|line| !of_example(line)).collect()
}

/// The sections of ups.conf: the name of each, and its settings.
fn sections(ups_conf: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in ups_conf.lines().map(str::trim) {
        if let Some(name) = section_name(line) {
            sections.push((name.to_string(), Vec::new()));
        } else if let (Some((_, settings)), Some((key, value))) = (sections.last_mut(), line.split_once('=')) {
            // A value may be quoted, and may have a comment after it.
            let value = value.trim();
            let value = match value.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or_default(),
                None => value.split('#').next().unwrap_or_default().trim(),
            };
            settings.push((key.trim().to_lowercase(), value.to_lowercase()));
        }
    }
    sections
}

/// The name of the section ups.conf has for a UPS already: one with its ids or, where none are
/// given, one that has its driver look for it. It is left as it is: who wrote it knew more.
fn section_of(ups_conf: &str, device: &Device) -> Option<String> {
    let (vendor, product) = device.id.split_once(':')?;
    sections(ups_conf).into_iter().find_map(|(name, settings)| {
        let get = |key: &str| settings.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_str());
        let same = match (get("vendorid"), get("productid")) {
            (None, None) => get("driver") == Some(device.driver) && get("port") == Some("auto"),
            (theirs, other) => theirs.is_none_or(|id| id == vendor) && other.is_none_or(|id| id == product),
        };
        same.then_some(name)
    })
}

/// ups.conf with a UPS added at its end, and the name given to it: one that is free.
fn with_ups(ups_conf: &str, device: &Device) -> (String, String) {
    let taken = sections(ups_conf);
    // Among one name more than there are sections, one is free.
    let name = (2..taken.len() + 2)
        .map(|number| format!("{NAME}{number}"))
        .fold(NAME.to_string(), |name, next| {
            if taken.iter().any(|(theirs, _)| *theirs == name) {
                next
            } else {
                name
            }
        });
    let gap = match ups_conf {
        "" => "",
        text if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let ids = device.ids().map_or_else(String::new, |(vendor, product)| {
        format!("    vendorid = {vendor}\n    productid = {product}\n")
    });
    let text = format!(
        "{ups_conf}{gap}[{name}]\n    # Written by the guided setup of ups-gui.\n    driver = {}\n    port = auto\n{ids}",
        device.driver
    );
    (name, text)
}

/// nut.conf with the mode of a computer that has its own UPS; None when its mode already starts
/// the driver and the server.
fn with_mode(nut_conf: &str) -> Option<String> {
    let mode = |line: &str| {
        let value = line.trim().strip_prefix("MODE=")?;
        Some(value.trim_matches(['"', '\'', ' ']).to_lowercase())
    };
    if nut_conf
        .lines()
        .filter_map(mode)
        .next_back()
        .is_some_and(|mode| ["standalone", "netserver", "manual"].contains(&mode.as_str()))
    {
        return None;
    }
    let kept = nut_conf.lines().filter(|line| mode(line).is_none());
    let lines: Vec<&str> = kept.chain(["MODE=standalone", ""]).collect();
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UPS of the trials: its driver takes its ids.
    fn device() -> Device {
        Device::of("0665:5161").unwrap()
    }

    #[test]
    fn a_ups_is_added_after_what_is_there() {
        let (name, text) = with_ups("", &device());
        assert_eq!(name, "ups");
        assert_eq!(
            text,
            "[ups]\n    # Written by the guided setup of ups-gui.\n    driver = nutdrv_qx\n    port = auto\n    \
             vendorid = 0665\n    productid = 5161\n"
        );
        let there = "maxretry = 3\n[ups]\ndriver = dummy-ups\nport = a.dev\n[ups2]\ndriver=snmp-ups";
        let (name, text) = with_ups(there, &device());
        assert_eq!(name, "ups3");
        assert!(text.starts_with(&format!("{there}\n\n[ups3]\n")));
        // One whose driver would not start with the ids.
        let (_, text) = with_ups("", &Device::of("0592:0002").unwrap());
        assert!(text.contains("bcmxcp_usb") && !text.contains("vendorid"));
        // What was written is found again: run twice, the setup adds one UPS.
        let (name, text) = with_ups(there, &device());
        assert_eq!(section_of(&text, &device()), Some(name));
    }

    #[test]
    fn a_ups_that_is_only_an_example_is_taken_away() {
        // As the NUT of openSUSE is installed.
        let ups_conf = "maxretry = 3\n# An example\n[myups]\n\tdriver = undefined\n\tport = /dev/undefined\n\n# The end\n";
        let upsmon_conf = "MONITOR myups@localhost 1 upsmaster 0123 master\nMINSUPPLIES 1\n";
        let (text, examples) = without_examples(ups_conf);
        assert_eq!(text, "maxretry = 3\n# An example\n\n# The end\n");
        assert_eq!(examples, ["myups"]);
        assert_eq!(without_monitors(upsmon_conf, &examples), "MINSUPPLIES 1\n");
        // One that someone described since, and what upsmon watches elsewhere, are theirs.
        let described = "[myups]\ndriver = usbhid-ups\nport = auto\n";
        assert_eq!(without_examples(described), (described.to_string(), vec![]));
        let elsewhere = "MONITOR myups@nas 1 me secret secondary\nMONITOR office@localhost 1 me secret primary\n";
        assert_eq!(without_monitors(elsewhere, &examples), elsewhere);
        // With the UPS described and the password left as it was, upsmon could not log in.
        let unfilled = "MONITOR myups@localhost 1 upsmaster @UPSD_INITIAL_MASTER_PASSWORD@ master\n";
        assert_eq!(without_monitors(&format!("{unfilled}{elsewhere}"), &[]), elsewhere);
    }

    #[test]
    fn nut_leaves_the_folder_selinux_keeps_it_out_of() {
        // As stat tells them on openSUSE, and as it would where the policy knew the folder.
        assert_eq!(
            owners_of_refused("system_u:object_r:var_lib_t:s0 upsd daemon\n"),
            Some("upsd daemon")
        );
        assert_eq!(owners_of_refused("system_u:object_r:nut_var_run_t:s0 upsd daemon\n"), None);
        // There is no such folder, or no SELinux.
        assert_eq!(owners_of_refused(""), None);
        assert_eq!(owners_of_refused("? upsd daemon\n"), None);
        let text = with_state_dir("MODE=standalone").unwrap();
        assert!(text.starts_with("MODE=standalone\n#") && text.ends_with("\nNUT_STATEPATH=/run/nut\n"));
        // Written once, and a folder someone chose is theirs.
        assert_eq!(with_state_dir(&text), None);
        assert_eq!(with_state_dir("MODE=none\nNUT_STATEPATH=/srv/nut\n"), None);
    }

    #[test]
    fn a_ups_someone_described_is_left_as_it_is() {
        let of = |text: &str| section_of(text, &device());
        assert_eq!(
            of("[mine]\n driver = nutdrv_qx\n port = auto # usb\n"),
            Some("mine".to_string())
        );
        assert_eq!(
            of("[a]\ndriver = \"blazer_usb\"\nport = \"auto\"\nvendorid = \"0665\"\nproductid = \"5161\""),
            Some("a".to_string())
        );
        assert_eq!(of("[a]\ndriver = nutdrv_qx\nport = auto\nvendorid = 06da\n"), None);
        assert_eq!(of("[a]\ndriver = nutdrv_qx\nport = /dev/ttyS0\n"), None);
        assert_eq!(of("# [a]\n# driver = nutdrv_qx\n# port = auto\n"), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn the_mode_is_written_only_where_nothing_would_start() {
        assert_eq!(with_mode("").as_deref(), Some("MODE=standalone\n"));
        assert_eq!(
            with_mode("# MODE=netserver\nMODE=none\nX=1").as_deref(),
            Some("# MODE=netserver\nX=1\nMODE=standalone\n")
        );
        for mode in ["MODE=standalone", "MODE=\"netserver\"\n", "MODE=none\nMODE='manual'"] {
            assert_eq!(with_mode(mode), None, "{mode}");
        }
    }

    #[test]
    fn only_what_ups_gui_had_upsmon_watch_is_taken_away() {
        let ours = "MONITOR ups@localhost 1 ups-gui secret primary\n";
        assert_eq!(watched_by_us(""), None);
        assert_eq!(
            watched_by_us("# MONITOR ups@localhost 1 me secret primary\nMINSUPPLIES 1\n"),
            None
        );
        assert_eq!(watched_by_us(&format!("MINSUPPLIES 1\n  {ours}")), Some(true));
        assert_eq!(watched_by_us("MONITOR ups@localhost 1 me secret primary"), Some(false));
        assert_eq!(
            watched_by_us(&format!("{ours}MONITOR ups@nas 0 me secret secondary")),
            Some(false)
        );
    }

    #[test]
    fn the_files_are_put_back_as_they_were() {
        let dir = std::env::temp_dir().join(format!("ups-gui-setup-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("ups.conf"), "maxretry = 3\n").unwrap();
        fs::write(dir.join("nut.conf"), "MODE=none\n").unwrap();
        let list = || {
            let mut names: Vec<String> = fs::read_dir(&dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        // Only root gives a file away: the group here is the one the test runs with.
        let mut files = Files::new(&dir);
        for (name, text) in [("ups.conf", "new"), ("nut.conf", "new"), ("ups.conf", "newer")] {
            files.write(name, text).unwrap();
        }
        assert_eq!(fs::read_to_string(dir.join("ups.conf")).unwrap(), "newer");
        assert_eq!(
            fs::read_to_string(dir.join("ups.conf.before-ups-gui")).unwrap(),
            "maxretry = 3\n"
        );
        assert_eq!(list().len(), 4);
        assert!(files.undo());
        assert!(!files.undo());
        assert_eq!(list(), ["nut.conf", "ups.conf"]);
        assert_eq!(fs::read_to_string(dir.join("ups.conf")).unwrap(), "maxretry = 3\n");
        assert_eq!(fs::read_to_string(dir.join("nut.conf")).unwrap(), "MODE=none\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_of_the_files_of_nut_is_kept_whole_and_for_root_alone() {
        let dir = std::env::temp_dir().join(format!("ups-gui-keep-test-{}", std::process::id()));
        let (conf, kept) = (dir.join("nut"), dir.join("lib").join("nut-good"));
        fs::create_dir_all(&conf).unwrap();
        fs::write(conf.join("ups.conf"), "[ups]\n").unwrap();
        fs::set_permissions(conf.join("ups.conf"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::write(conf.join("upssched.conf"), "not ours\n").unwrap();
        // A copy before it, with a file the new one does not have, is replaced whole.
        fs::create_dir_all(&kept).unwrap();
        fs::write(kept.join("upsmon.conf"), "old\n").unwrap();

        let setup = Setup {
            ups: "ups",
            upsmon: true,
        };
        keep(&conf, &kept, Some(&setup)).unwrap();
        let mut names: Vec<String> = fs::read_dir(&kept)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["ups-name", "ups.conf", "upsmon"]);
        assert_eq!(fs::read_to_string(kept.join(UPS_NAME)).unwrap(), "ups\n");
        assert_eq!(fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(
            fs::metadata(kept.join("ups.conf")).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(!kept.with_extension("new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_repair_turns_on_only_a_shutdown_that_was_chosen() {
        let dir = std::env::temp_dir().join(format!("ups-gui-upsmon-test-{}", std::process::id()));
        let (conf, kept) = (dir.join("nut"), dir.join("nut-good"));
        fs::create_dir_all(&conf).unwrap();
        // The line of ups-gui stays there also after "leave it on", which only turns the service off.
        fs::write(conf.join("upsmon.conf"), "MONITOR ups@localhost 1 ups-gui x primary\n").unwrap();
        for upsmon in [true, false] {
            keep(&conf, &kept, Some(&Setup { ups: "ups", upsmon })).unwrap();
            assert_eq!(had_shutdown(&kept), upsmon);
        }
        // The copy of a version that did not say it.
        fs::remove_file(kept.join(UPSMON)).unwrap();
        assert!(!had_shutdown(&kept));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_put_back_already_are_not_kept_as_those_of_before() {
        let dir = std::env::temp_dir().join(format!("ups-gui-again-test-{}", std::process::id()));
        let (conf, good) = (dir.join("nut"), dir.join("nut-good"));
        fs::create_dir_all(&conf).unwrap();
        fs::write(conf.join("ups.conf"), "[ups]\n").unwrap();
        keep(&conf, &good, None).unwrap();
        assert!(as_kept(&conf, &good));
        // A file the copy has nothing of is not one a repair changes.
        fs::write(conf.join("upsd.users"), "[me]\n").unwrap();
        assert!(as_kept(&conf, &good));
        fs::write(conf.join("ups.conf"), "[mine]\n").unwrap();
        assert!(!as_kept(&conf, &good));
        fs::remove_file(conf.join("ups.conf")).unwrap();
        assert!(!as_kept(&conf, &good));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_plain_name_of_a_ups_reaches_a_command() {
        assert!(plain("ups") && plain("ups_2.office-a"));
        for odd in ["", "-x", "ups;rm", "ups name", "ups\n", "../ups"] {
            assert!(!plain(odd), "{odd}");
        }
    }

    #[test]
    fn nut_sleeps_with_the_computer_and_only_what_ran_wakes_up() {
        let lines: Vec<&str> = SLEEP_SERVICE.lines().collect();
        for line in [
            "[Unit]",
            "Before=sleep.target",
            "StopWhenUnneeded=yes",
            "RemainAfterExit=yes",
            "RuntimeDirectory=ups-gui-nut-sleep",
            "WorkingDirectory=/run/ups-gui-nut-sleep",
            "WantedBy=sleep.target",
        ] {
            assert!(lines.contains(&line), "{line}");
        }
        let of = |key: &str| -> Vec<&str> { lines.iter().filter_map(|line| line.strip_prefix(key)).collect() };
        let (starts, stops) = (of("ExecStart="), of("ExecStop="));
        // A step that fails must not leave NUT stopped after the sleep: systemd would skip the rest.
        assert!(starts.iter().chain(&stops).all(|command| command.starts_with('-')));
        // What runs is noted first, upsmon is stopped and waited for, then the drivers, with no wait.
        assert!(starts[0].contains("--state=active") && starts[0].ends_with(">ran'"));
        assert!(starts[1].contains("nut-monitor.service") && !starts[1].contains("--no-block"));
        assert!(starts[2].contains("--no-block stop $$(cat ran)"));
        assert!(stops.len() == 1 && stops[0].contains("--no-block start $$(cat ran)"));
        for path in [setup::SLEEP_PACKAGED, setup::SLEEP_WRITTEN] {
            assert_eq!(Path::new(path).file_name(), Some("ups-gui-nut-sleep.service".as_ref()));
        }
        // An edited copy of the one of the package is not taken for one ups-gui wrote.
        assert!(!SLEEP_SERVICE.starts_with(WRITTEN_BY_US));
    }

    #[test]
    fn the_service_of_the_package_is_hidden_by_none_that_ups_gui_wrote() {
        let dir = std::env::temp_dir().join(format!("ups-gui-sleep-service-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (packaged, written) = (dir.join("packaged"), dir.join("written"));
        let settle = || settle_sleep_service(&packaged, &written).unwrap();

        // No package: it is written, once, in the place of an older one too.
        assert!(settle() && !settle());
        let text = fs::read_to_string(&written).unwrap();
        assert!(text.starts_with(WRITTEN_BY_US) && text.ends_with(SLEEP_SERVICE));
        assert_eq!(fs::metadata(&written).unwrap().mode() & 0o777, 0o644);
        fs::write(&written, "# Written by ups-gui --setup-nut and --repair-nut.\n[Unit]\n").unwrap();
        assert!(settle());
        assert_eq!(fs::read_to_string(&written).unwrap(), text);

        // With the package it goes, and is not written again.
        fs::write(&packaged, SLEEP_SERVICE).unwrap();
        assert!(settle() && !settle());
        assert!(!written.exists());

        // One of someone else stays, with the package and without.
        fs::write(&written, "[Unit]\n").unwrap();
        assert!(!settle());
        fs::remove_file(&packaged).unwrap();
        assert!(!settle());
        assert_eq!(fs::read_to_string(&written).unwrap(), "[Unit]\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_group_of_nut_is_read_by_its_name() {
        assert_eq!(group_in("root:x:0:\nnut:x:117:\n", GROUPS[0]), Some(117));
        assert_eq!(group_in("root:x:0:\nnutty:x:5:\nnut", GROUPS[0]), None);
    }
}
