//! The settings file, the start at login and the single-instance locks.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The server of the standalone mode: upsd on this computer.
pub const LOCAL_HOST: &str = "localhost";

/// The id of the application: the name of its desktop entry, of its icon and of its AppStream data.
pub const APP_ID: &str = "io.github.anto294.ups-gui";

/// The port upsd listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 3493;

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
/// The look of the tray icon: chosen by the desktop theme, or fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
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
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Contrast => "contrast",
        }
    }

    /// The style of a name; automatic for one that is none.
    pub fn from_name(name: &str) -> Self {
        [Self::Light, Self::Dark, Self::Contrast]
            .into_iter()
            .find(|style| style.name() == name)
            .unwrap_or(Self::Auto)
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
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// The folder of the user's settings: XDG_CONFIG_HOME, or ~/.config.
fn xdg_config() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home().join(".config"),
    }
}

/// The settings file.
fn config_path() -> PathBuf {
    xdg_config().join("ups-gui/config.toml")
}

/// The desktop entry that starts the icon at login.
fn autostart_path() -> PathBuf {
    xdg_config().join(format!("autostart/{APP_ID}.desktop"))
}

// ---------------------------
//   Config impl
// ---------------------------
impl Config {
    /// True when upsd is on this computer (standalone mode); otherwise ups-gui is the client of a
    /// server on the network. The mode is not stored: it follows the host.
    pub fn is_local(&self) -> bool {
        matches!(self.host.trim(), "" | "localhost" | "127.0.0.1" | "::1")
    }

    /// The settings on disk; the defaults when the file is missing or does not parse.
    pub fn load() -> Self {
        fs::read_to_string(config_path())
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the settings, creating their folder when needed. The file is written beside
    /// itself and renamed: the tray icon, another process, reads it at every turn and must never
    /// find half of it, which would send it back to the defaults.
    pub fn save(&self) -> io::Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        let partial = path.with_extension("toml.partial");
        fs::write(&partial, text)?;
        fs::rename(partial, path)
    }
}

// ---------------------------
//   Start at login
// ---------------------------
/// Whether the icon starts at login.
pub fn autostart_enabled() -> bool {
    autostart_path().exists()
}

/// Turns the start at login on, with a desktop entry that runs this binary hidden, or off.
pub fn set_autostart(enabled: bool) -> io::Result<()> {
    let path = autostart_path();
    if !enabled {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let exe = std::env::current_exe()?;
    let exec = exec_quoted(&exe.to_string_lossy())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path of the program has a control character"))?;
    fs::write(
        path,
        format!(
            "[Desktop Entry]\nType=Application\nName=UPS Monitor\nExec={exec} --hidden\nIcon={APP_ID}\nX-GNOME-Autostart-enabled=true\n"
        ),
    )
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
/// An exclusive lock for the session; None when another process holds it.
/// The lock lasts as long as the File returned.
pub fn lock(name: &str) -> Option<File> {
    let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::temp_dir(),
    };
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(name))
        .ok()?;
    // SAFETY: flock on a valid descriptor that `file` owns.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    (rc == 0).then_some(file)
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
        // An icon style of a later version does not cost the file its other settings.
        let cfg: Config = toml::from_str("host = \"nas.lan\"\nicon = \"neon\"").unwrap();
        assert_eq!((cfg.host.as_str(), cfg.icon), ("nas.lan", IconStyle::Auto));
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
