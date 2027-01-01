//! The settings file, the start at login and the single-instance locks.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::{t, tf};
use crate::launch;

/// The server of the standalone mode: upsd on this computer.
pub const LOCAL_HOST: &str = "localhost";

/// The id of the application: the name of its desktop entry, of its icon and of its AppStream data.
pub const APP_ID: &str = "io.github.anto294.ups-gui";

/// The port upsd listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 3493;

/// The lock of the resident process, the tray icon: one per session.
pub const TRAY_LOCK: &str = "ups-gui-tray.lock";

/// The charges the computer can be turned off at, in percent: the lowest and the highest.
pub const SHUTDOWN_CHARGES: (u8, u8) = (5, 95);

/// The runtimes left the computer can be turned off at, in minutes: the shortest and the longest.
pub const SHUTDOWN_RUNTIMES: (u32, u32) = (1, 120);

/// The times on battery the computer can be turned off after, in minutes: the shortest and the
/// longest.
pub const SHUTDOWN_TIMES: (u32, u32) = (1, 240);

/// The longest runtime a warning can be asked for, in minutes.
pub const MAX_WARN_RUNTIME: u32 = 120;

// ---------------------------
//   Config
// ---------------------------
/// The settings, as ~/.config/ups-gui/config.toml keeps them. A setting the file lacks takes its default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The computer upsd runs on.
    pub host: String,
    /// The port of upsd.
    pub port: u16,
    /// The UPS to show; empty for the first one upsd lists.
    pub ups: String,
    /// Seconds between two readings.
    pub interval: u64,
    /// Whether power changes are notified.
    pub notify: bool,
    /// On battery, the minutes of runtime left under which a warning is notified; 0 for never.
    pub warn_runtime: u32,
    /// Whether the tray icon has the system save power in a blackout, so that the battery lasts longer.
    pub save_power: bool,
    /// When the tray icon turns this computer off in a blackout.
    pub shutdown: ShutdownWhen,
    /// The charge of the battery it is turned off at, in percent, when `shutdown` is by charge.
    pub shutdown_charge: u8,
    /// The runtime left it is turned off at, in minutes, when `shutdown` is by runtime.
    pub shutdown_runtime: u32,
    /// The time on battery it is turned off after, in minutes, when `shutdown` is by time.
    pub shutdown_time: u32,
    /// What turning it off is.
    pub shutdown_action: ShutdownAction,
    /// The look of the tray icon.
    pub icon: IconStyle,
    /// The model of the UPS, by its name in the models table; empty to let the table tell it.
    pub model: String,
    /// The advanced interface, with every value and every setting; false for the easy one, which
    /// shows the essentials in plain words.
    pub advanced: bool,
}

// ---------------------------
//   IconStyle
// ---------------------------
/// The look of the tray icon: minimal, or coloured with an outline chosen by the desktop theme or fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    /// Of one colour, as the battery of a laptop in the same panel: the desktop's own icon where it has one.
    Minimal,
    /// A light outline, for dark panels.
    Light,
    /// A dark outline, for light panels.
    Dark,
    /// A light outline with a dark halo, readable on any background.
    Contrast,
    /// Light or dark by the desktop theme; contrast when the theme is not known. Also what a
    /// value the file has and this version does not know is read as, so that the other settings
    /// of the file still count.
    #[default]
    #[serde(other)]
    Auto,
}

// ---------------------------
//   IconStyle impl
// ---------------------------
impl IconStyle {
    /// The style as the settings file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Minimal => "minimal",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Contrast => "contrast",
        }
    }

    /// The style of a name; automatic for one that is none.
    pub fn from_name(name: &str) -> Self {
        [Self::Minimal, Self::Light, Self::Dark, Self::Contrast]
            .into_iter()
            .find(|style| style.name() == name)
            .unwrap_or(Self::Auto)
    }
}

// ---------------------------
//   ShutdownWhen
// ---------------------------
/// When the tray icon turns this computer off in a blackout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShutdownWhen {
    /// At a charge of the battery; before it, if the battery is almost empty or NUT orders it.
    Charge,
    /// At a runtime left, with the same exceptions.
    Runtime,
    /// After a time on battery, with the same exceptions.
    Time,
    /// When NUT orders it: the FSD flag, that upsmon sets on the server.
    Fsd,
    /// Never: it is left to upsmon. Also what a value this version does not know is read as.
    #[default]
    #[serde(other)]
    Never,
}

// ---------------------------
//   ShutdownWhen impl
// ---------------------------
impl ShutdownWhen {
    /// Every choice, in the order the settings show them.
    pub const ALL: [Self; 5] = [Self::Never, Self::Charge, Self::Runtime, Self::Time, Self::Fsd];

    /// The choice as the settings file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Charge => "charge",
            Self::Runtime => "runtime",
            Self::Time => "time",
            Self::Fsd => "fsd",
        }
    }

    /// The choice of a name; never for one that is none.
    pub fn from_name(name: &str) -> Self {
        Self::ALL.into_iter().find(|when| when.name() == name).unwrap_or_default()
    }
}

// ---------------------------
//   ShutdownAction
// ---------------------------
/// What the tray icon does to turn this computer off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShutdownAction {
    /// It saves what is open to the disk and turns off; where that fails, it shuts down.
    Hibernate,
    /// It shuts down. Also what a value this version does not know is read as.
    #[default]
    #[serde(other)]
    PowerOff,
}

// ---------------------------
//   ShutdownAction impl
// ---------------------------
impl ShutdownAction {
    /// The actions, in the order the settings show them.
    pub const ALL: [Self; 2] = [Self::PowerOff, Self::Hibernate];

    /// The action as the settings file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::PowerOff => "poweroff",
            Self::Hibernate => "hibernate",
        }
    }

    /// The action of a name; the shutdown for one that is none.
    pub fn from_name(name: &str) -> Self {
        Self::ALL.into_iter().find(|action| action.name() == name).unwrap_or_default()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: LOCAL_HOST.into(),
            port: DEFAULT_PORT,
            ups: String::new(),
            interval: 5,
            notify: true,
            warn_runtime: 5,
            save_power: true,
            shutdown: ShutdownWhen::Never,
            shutdown_charge: 30,
            shutdown_runtime: 5,
            shutdown_time: 10,
            shutdown_action: ShutdownAction::PowerOff,
            icon: IconStyle::Auto,
            model: String::new(),
            advanced: false,
        }
    }
}

// ---------------------------
//   Paths
// ---------------------------
/// The home folder; the root when the environment names none.
pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// The folder of the user's settings: XDG_CONFIG_HOME, or ~/.config.
pub(crate) fn xdg_config() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home().join(".config"),
    }
}

/// The folder of what ups-gui records as it runs: XDG_STATE_HOME, or ~/.local/state, and its
/// own folder in it.
pub fn state_dir() -> PathBuf {
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home().join(".local/state"),
    };
    base.join("ups-gui")
}

/// The settings file.
pub fn config_path() -> PathBuf {
    xdg_config().join("ups-gui/config.toml")
}

/// The desktop entry that starts the icon at login.
fn autostart_path() -> PathBuf {
    xdg_config().join(format!("autostart/{APP_ID}.desktop"))
}

// ---------------------------
//   is_this_computer
// ---------------------------
/// Whether a host, as the settings name it, is this computer.
pub fn is_this_computer(host: &str) -> bool {
    matches!(host.trim(), "" | "localhost" | "127.0.0.1" | "::1")
}

// ---------------------------
//   Config impl
// ---------------------------
impl Config {
    /// True when upsd is on this computer (standalone mode); otherwise ups-gui is the client of a
    /// server on the network. The mode is not stored: it follows the host.
    pub fn is_local(&self) -> bool {
        is_this_computer(&self.host)
    }

    /// These settings as a form gave them, made valid: no server is this computer, no port is
    /// the port of upsd, the interval stays between a second and five minutes, and the warning
    /// on the runtime and the limits to turn off at within their ranges.
    #[must_use]
    pub fn checked(mut self) -> Self {
        self.host = self.host.trim().to_string();
        if self.host.is_empty() {
            self.host = LOCAL_HOST.to_string();
        }
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self.interval = self.interval.clamp(1, 300);
        self.warn_runtime = self.warn_runtime.min(MAX_WARN_RUNTIME);
        self.shutdown_charge = self.shutdown_charge.clamp(SHUTDOWN_CHARGES.0, SHUTDOWN_CHARGES.1);
        self.shutdown_runtime = self.shutdown_runtime.clamp(SHUTDOWN_RUNTIMES.0, SHUTDOWN_RUNTIMES.1);
        self.shutdown_time = self.shutdown_time.clamp(SHUTDOWN_TIMES.0, SHUTDOWN_TIMES.1);
        self
    }

    /// The settings on disk; the defaults when the file is missing, and why it cannot be read
    /// when it is there and does not parse. What the program then does is for the caller to say:
    /// the defaults, with no shutdown among them, are not what the user chose.
    pub fn read() -> Result<Self, String> {
        Self::parsed(fs::read_to_string(config_path()))
    }

    /// The settings of a file as it was read. One with nothing in it is not one that ups-gui wrote: the
    /// power that goes away, or a full disk, may leave that of what the user chose.
    fn parsed(text: io::Result<String>) -> Result<Self, String> {
        match text {
            Ok(text) if text.trim().is_empty() => Err(t("settings.empty").to_string()),
            Ok(text) => toml::from_str(&text).map_err(|e| {
                // Among its lines the parser draws the place: the first says where, the last what.
                let error = e.to_string();
                let place = error.lines().next().unwrap_or_default().trim().to_string();
                format!("{place}: {}", e.message())
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The settings on disk; the defaults when the file is missing or cannot be read.
    pub fn load() -> Self {
        Self::read().unwrap_or_default()
    }

    /// The settings on disk, or those given when they cannot be read. A window goes by these and not by
    /// those it remembers: the panel of Plasma, a command or the other window may have changed one.
    #[must_use]
    pub fn current(remembered: &Self) -> Self {
        Self::read().unwrap_or_else(|_| remembered.clone())
    }

    /// Writes the settings. The tray icon, another process, reads them at every turn.
    pub fn save(&self) -> io::Result<()> {
        let path = config_path();
        if Self::read().is_err() {
            // The file holds what the user had chosen, unreadable as it is: it is kept aside.
            let _ = fs::rename(&path, path.with_extension("toml.unreadable"));
        }
        replace(&path, &toml::to_string_pretty(self).map_err(io::Error::other)?)
    }
}

/// Whether ups-gui was never set up here: no settings were ever saved.
pub fn first_start() -> bool {
    !config_path().exists()
}

// ---------------------------
//   store
// ---------------------------
/// Saves the settings of a window, and the start at login with them. The error is a text for
/// the user, in the language of the session.
pub fn store(cfg: &Config, autostart: bool) -> Result<(), String> {
    cfg.save()
        .and_then(|()| set_autostart(autostart))
        .map_err(|e| tf("settings.save_failed", &[&e]))
}

// ---------------------------
//   Start at login
// ---------------------------
/// Whether the icon starts at login.
pub fn autostart_enabled() -> bool {
    autostart_path().exists()
}

/// Turns the start at login on, with a desktop entry that runs the tray icon hidden, or off.
pub fn set_autostart(enabled: bool) -> io::Result<()> {
    let path = autostart_path();
    if !enabled {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    // The program of the icon, not this one: a window saves the settings. By its path when it
    // is found, so that the entry works with a program that is not on PATH at login.
    let exec = match launch::tray_program() {
        Some(program) => exec_quoted(&program.to_string_lossy())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path of the program has a control character"))?,
        None => launch::TRAY_PROGRAM.to_string(),
    };
    replace(
        &path,
        &format!(
            "[Desktop Entry]\nType=Application\nName=UPS Monitor\nExec={exec} --hidden\nIcon={APP_ID}\nX-GNOME-Autostart-enabled=true\n"
        ),
    )
}

// ---------------------------
//   replace
// ---------------------------
/// Writes a file whole, creating its folder when needed: beside itself first and then in its place, so
/// that a reader finds what it held before or what it holds now.
///
/// So does the next start of a computer whose power went away meanwhile, which is what ups-gui is about:
/// the disk is asked to have the text before the name, and then the name. Left to itself it may put
/// the name down first, as XFS does, and the file is empty.
pub(crate) fn replace(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    // Two programs may save at once, such as the window and the panel of Plasma: each has its own.
    let mut beside = path.as_os_str().to_owned();
    beside.push(format!(".{}.partial", std::process::id()));
    let written = File::create(&beside).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    if let Err(e) = written.and_then(|()| fs::rename(&beside, path)) {
        let _ = fs::remove_file(&beside);
        return Err(e);
    }
    // Where a folder cannot be asked, as on some network disks, the name is there within seconds.
    let _ = File::open(dir).and_then(|dir| dir.sync_all());
    Ok(())
}

// ---------------------------
//   exec_quoted
// ---------------------------
/// A path as a quoted argument of a desktop entry's Exec line. The Desktop Entry Specification
/// escapes twice: inside the quotes a backslash goes before " ` $ and \, and the value being a
/// string, each backslash is then written twice; a % is doubled. None for a path with a control
/// character, which no entry can carry.
fn exec_quoted(path: &str) -> Option<String> {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            c if c.is_control() => return None,
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

// ---------------------------
//   lock
// ---------------------------
/// Where the files that last as long as the session are kept: its locks and its sockets.
pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::temp_dir(),
    }
}

/// An exclusive lock for the session; None when another process holds it.
/// The lock lasts as long as the File returned.
pub fn lock(name: &str) -> Option<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime_dir().join(name))
        .ok()?;
    // SAFETY: flock on a valid descriptor that `file` owns.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    (rc == 0).then_some(file)
}

/// Whether a process holds the lock of that name. It is read from the list of the kernel and not
/// tried: to take the lock, even for an instant, could keep its owner from starting.
pub fn lock_held(name: &str) -> bool {
    let Ok(inode) = fs::metadata(runtime_dir().join(name)).map(|file| file.ino()) else {
        return false;
    };
    fs::read_to_string("/proc/locks").is_ok_and(|list| holds_lock(&list, inode))
}

/// Whether a list of locks, as /proc/locks gives it, has an exclusive flock on that file:
/// "1: FLOCK  ADVISORY  WRITE 10658 00:2f:430 0 EOF". One waited for has an arrow before FLOCK.
fn holds_lock(list: &str, inode: u64) -> bool {
    list.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.get(1) == Some(&"FLOCK")
            && fields.get(3) == Some(&"WRITE")
            && fields.get(5).and_then(|file| file.rsplit(':').next()) == Some(inode.to_string().as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_follows_the_host_and_the_icon_style_is_read() {
        assert!(Config::default().is_local());
        let cfg: Config = toml::from_str("host = \"nas.lan\"\nicon = \"dark\"").unwrap();
        assert!(!cfg.is_local());
        assert_eq!(cfg.icon, IconStyle::Dark);
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert_eq!(cfg.shutdown, ShutdownWhen::Never);
        let cfg: Config = toml::from_str("shutdown = \"fsd\"\nshutdown_charge = 50").unwrap();
        assert_eq!((cfg.shutdown, cfg.shutdown_charge), (ShutdownWhen::Fsd, 50));
        assert_eq!(ShutdownWhen::from_name("charge"), ShutdownWhen::Charge);
        let cfg: Config = toml::from_str("shutdown = \"time\"\nshutdown_action = \"hibernate\"").unwrap();
        assert_eq!(
            (cfg.shutdown, cfg.shutdown_action),
            (ShutdownWhen::Time, ShutdownAction::Hibernate)
        );
        let cfg: Config = toml::from_str("shutdown_action = \"explode\"").unwrap();
        assert_eq!(cfg.shutdown_action, ShutdownAction::PowerOff);
        // The file is read back as it was written.
        for when in ShutdownWhen::ALL {
            for action in ShutdownAction::ALL {
                let cfg = Config {
                    shutdown: when,
                    shutdown_action: action,
                    ..Config::default()
                };
                assert_eq!(
                    Config::parsed(toml::to_string_pretty(&cfg).map_err(io::Error::other)),
                    Ok(cfg)
                );
                assert_eq!(ShutdownWhen::from_name(when.name()), when);
                assert_eq!(ShutdownAction::from_name(action.name()), action);
            }
        }
        // An icon style of a later version does not cost the file its other settings.
        let cfg: Config = toml::from_str("host = \"nas.lan\"\nicon = \"neon\"").unwrap();
        assert_eq!((cfg.host.as_str(), cfg.icon), ("nas.lan", IconStyle::Auto));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_told_from_one_that_is_not_there() {
        assert_eq!(Config::parsed(Err(io::ErrorKind::NotFound.into())), Ok(Config::default()));
        assert!(Config::parsed(Err(io::ErrorKind::PermissionDenied.into())).is_err());
        let broken = Config::parsed(Ok("shutdown = \"charge\"\nport = \"a\"".into())).unwrap_err();
        assert!(broken.contains("line 2"), "{broken}");
        assert!(!broken.contains('\n'));
        // One with nothing in it does not say that the user chose no shutdown.
        for empty in ["", "\n"] {
            assert_eq!(Config::parsed(Ok(empty.into())), Err("the file is empty".into()));
        }
    }

    #[test]
    fn a_file_is_replaced_whole_or_not_at_all() {
        let base = std::env::temp_dir().join(format!("ups-gui-replace-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = base.join("new/config.toml");
        for text in ["one", "two"] {
            replace(&file, text).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        // What cannot take its place leaves what is there, and nothing beside it.
        assert!(replace(&base.join("new"), "three").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        let names = |dir: &Path| fs::read_dir(dir).unwrap().count();
        assert_eq!((names(&base), names(&base.join("new"))), (1, 1));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn settings_from_a_form_are_made_valid() {
        let cfg = Config {
            host: "  ".into(),
            port: 0,
            interval: 0,
            ..Config::default()
        }
        .checked();
        assert_eq!((cfg.host.as_str(), cfg.port, cfg.interval), (LOCAL_HOST, DEFAULT_PORT, 1));
        let cfg = Config {
            host: " nas.lan ".into(),
            port: 3500,
            interval: 4000,
            warn_runtime: 100_000,
            shutdown_charge: 200,
            shutdown_runtime: 0,
            shutdown_time: 9999,
            ..Config::default()
        }
        .checked();
        assert_eq!((cfg.host.as_str(), cfg.port, cfg.interval), ("nas.lan", 3500, 300));
        assert_eq!(cfg.warn_runtime, MAX_WARN_RUNTIME);
        assert_eq!(cfg.shutdown_charge, SHUTDOWN_CHARGES.1);
        assert_eq!(
            (cfg.shutdown_runtime, cfg.shutdown_time),
            (SHUTDOWN_RUNTIMES.0, SHUTDOWN_TIMES.1)
        );
    }

    #[test]
    fn a_lock_is_found_in_the_list_of_the_kernel() {
        let list = "1: POSIX  ADVISORY  WRITE 99 00:24:430 0 EOF\n\
                    2: FLOCK  ADVISORY  WRITE 10658 00:2f:430 0 EOF\n\
                    2: -> FLOCK  ADVISORY  WRITE 10700 00:2f:435 0 EOF\n";
        assert!(holds_lock(list, 430));
        assert!(!holds_lock(list, 435));
        assert!(!holds_lock(list, 30));
    }

    #[test]
    fn a_path_is_quoted_for_an_exec_line() {
        assert_eq!(exec_quoted("/usr/bin/ups-gui").as_deref(), Some("\"/usr/bin/ups-gui\""));
        assert_eq!(
            exec_quoted(r#"/opt/a b/$x"y\z%"#).as_deref(),
            Some(r#""/opt/a b/\\$x\\"y\\\\z%%""#)
        );
        assert_eq!(exec_quoted("/opt/a\nb"), None);
    }
}
