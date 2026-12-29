//! The panel of Plasma: an applet of its system tray, beside those of the battery and of the
//! network, that takes the place of the icon on KDE when it is installed. It is drawn by Plasma, in
//! QML; what it shows comes from here, in a file of the session that `ups-gui --status` prints.
//!
//! Plasma shows the applet only while this program holds its name on the bus of the session: it is
//! there while the readings run, as the icon was, and gone with them.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use crate::config::{self, Config};
use crate::i18n::tf;
use crate::launch;
use zbus::blocking::{connection, Connection};
use zbus::names::BusName;

/// The applet, as Plasma knows it: the name of its folder and of its package.
pub const ID: &str = "io.github.anto294.ups-gui";

/// The name held on the bus while the readings run: the applet is shown only while it is there.
pub const BUS_NAME: &str = "io.github.anto294.UpsGui";

/// The file of the session that has what the applet shows.
const STATUS_FILE: &str = "ups-gui-status.json";

/// What the name of the file of a coloured icon starts with; its look follows.
const PICTURE: &str = "ups-gui-icon-";

/// How long the bus has to answer: the readings, and a shutdown with them, wait for it.
const ANSWER: Duration = Duration::from_secs(2);

/// Where the data of applications is looked for when the environment does not say.
const DATA_DIRS: &str = "/usr/local/share:/usr/share";

// ---------------------------
//   Applet
// ---------------------------
/// The applet of this session, from the first thing it is told until the program ends.
pub struct Applet {
    /// The file it reads.
    path: PathBuf,
    /// The bus of the session; the name is asked for once the file is there, so that the applet
    /// never comes up empty.
    bus: Connection,
    /// Whether the name is held.
    named: bool,
    /// The coloured icon drawn last, when the panel has it in place of the desktop's own.
    picture: Option<PathBuf>,
}

// ---------------------------
//   Applet impl
// ---------------------------
impl Applet {
    /// The applet, on Plasma when it is installed; None elsewhere, and where the session has no
    /// folder of its own or no bus: the icon stands in for it there.
    pub fn start() -> Option<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if !is_plasma(&desktop) || !installed(&data_dirs()) {
            return None;
        }
        let path = status_path()?;
        let bus = connection::Builder::session().ok()?.method_timeout(ANSWER).build().ok()?;
        // Those of an icon that was killed, or that became a new version of itself.
        sweep(path.parent()?);
        Some(Self {
            path,
            bus,
            named: false,
            picture: None,
        })
    }

    /// Hands the applet what it shows: a JSON object, which only it reads. The file is replaced
    /// whole, so that it never reads one half written.
    pub fn show(&mut self, status: &str) {
        if let Err(e) = write(&self.path, status.as_bytes()) {
            eprintln!("ups-gui: {}: {e}", self.path.display());
            return;
        }
        if !self.named {
            // Plasma learns of an applet installed while it runs from this word, which the tools of
            // KDE say once they have installed one: a package of the system does not. It is not
            // news to a Plasma that knows the applet already.
            let installed = self.bus.emit_signal(
                None::<BusName>,
                "/KPackage/Plasma/Applet",
                "org.kde.plasma.kpackage",
                "packageInstalled",
                &(ID,),
            );
            if let Err(e) = installed {
                eprintln!("ups-gui: {ID}: {e}");
            }
            match self.bus.request_name(BUS_NAME) {
                Ok(()) => self.named = true,
                Err(e) => eprintln!("ups-gui: {BUS_NAME}: {e}"),
            }
        }
    }
}

impl Applet {
    /// The file of the coloured icon of a look: `name` tells the look, `draw` makes the PNG. Each
    /// look has a file of its own, since Plasma does not read a file again under the same name;
    /// the one before goes. None when it cannot be written.
    pub fn picture(&mut self, name: &str, draw: impl FnOnce() -> Vec<u8>) -> Option<String> {
        let path = self.path.with_file_name(format!("{PICTURE}{name}.png"));
        if self.picture.as_ref() != Some(&path) {
            if let Err(e) = write(&path, &draw()) {
                eprintln!("ups-gui: {}: {e}", path.display());
                return None;
            }
            if let Some(before) = self.picture.replace(path.clone()) {
                let _ = fs::remove_file(before);
            }
        }
        Some(path.to_string_lossy().into_owned())
    }
}

impl Drop for Applet {
    /// The applet goes with the name, and what it read with it.
    fn drop(&mut self) {
        let _ = self.bus.release_name(BUS_NAME);
        let _ = fs::remove_file(&self.path);
        if let Some(picture) = &self.picture {
            let _ = fs::remove_file(picture);
        }
    }
}

// ---------------------------
//   switch
// ---------------------------
/// The options that turn a setting on or off, as the switches of the panel do.
pub const SWITCHES: [&str; 2] = ["--notify=", "--save-power="];

/// The setting an argument turns on or off; None when it is not one of the switches.
pub fn switch_of(arg: &str) -> Option<(&'static str, bool)> {
    SWITCHES.iter().find_map(|option| match arg.strip_prefix(option)? {
        "on" => Some((*option, true)),
        "off" => Some((*option, false)),
        _ => None,
    })
}

/// What `ups-gui --notify=on` and the like do: saves the setting, and has the icon read it at
/// once. A settings file that cannot be read is left as it is.
pub fn switch(option: &str, on: bool) -> ExitCode {
    let mut cfg = match Config::read() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("ups-gui: {}", tf("settings.unreadable", &[&e]));
            return ExitCode::FAILURE;
        }
    };
    if option == SWITCHES[0] {
        cfg.notify = on;
    } else {
        cfg.save_power = on;
    }
    if let Err(e) = cfg.save() {
        eprintln!("ups-gui: {}", tf("settings.save_failed", &[&e]));
        return ExitCode::FAILURE;
    }
    launch::reload_icon();
    ExitCode::SUCCESS
}

// ---------------------------
//   print_status
// ---------------------------
/// What `ups-gui --status` does: prints what the applet shows, for it to read. With no readings
/// running, nothing, and it fails: an icon that was killed leaves its file, which is of no use.
pub fn print_status() -> ExitCode {
    let path = status_path().filter(|_| config::lock_held(config::TRAY_LOCK));
    match path.map(fs::read_to_string) {
        Some(Ok(status)) => {
            print!("{status}");
            ExitCode::SUCCESS
        }
        _ => ExitCode::FAILURE,
    }
}

/// The file of the applet, in the folder of the session: only there is it the user's own.
fn status_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(STATUS_FILE))
}

/// Takes away the coloured icons left in a folder.
fn sweep(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().starts_with(PICTURE) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Writes a file whole: beside it first, then in its place.
fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let next = path.with_file_name(format!(".{}.{}", name.to_string_lossy(), std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&next)?;
    file.write_all(data)?;
    drop(file);
    fs::rename(&next, path)
}

/// Whether a desktop, as XDG_CURRENT_DESKTOP names it, is KDE Plasma.
fn is_plasma(desktop: &str) -> bool {
    desktop.split(':').any(|name| name.eq_ignore_ascii_case("KDE"))
}

/// The folders of the data of applications: the user's own first, as Plasma looks in them.
fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
    let dirs = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
    home.into_iter()
        .chain(std::env::split_paths(dirs.as_deref().unwrap_or(DATA_DIRS)))
        .collect()
}

/// Whether the applet is installed in one of the folders.
fn installed(dirs: &[PathBuf]) -> bool {
    dirs.iter()
        .any(|dir| dir.join("plasma/plasmoids").join(ID).join("metadata.json").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_applet_is_for_plasma_where_it_is_installed() {
        assert!(is_plasma("KDE") && is_plasma("ubuntu:KDE"));
        assert!(!is_plasma("GNOME") && !is_plasma(""));
        let dir = std::env::temp_dir().join(format!("ups-gui-applet-{}", std::process::id()));
        let package = dir.join("plasma/plasmoids").join(ID);
        fs::create_dir_all(&package).unwrap();
        assert!(!installed(std::slice::from_ref(&dir)));
        fs::write(package.join("metadata.json"), "{}").unwrap();
        assert!(installed(&[PathBuf::from("/nowhere"), dir.clone()]));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_switch_is_on_or_off_and_nothing_else() {
        assert_eq!(switch_of("--notify=on"), Some(("--notify=", true)));
        assert_eq!(switch_of("--save-power=off"), Some(("--save-power=", false)));
        assert_eq!(switch_of("--notify=yes"), None);
        assert_eq!(switch_of("--notify"), None);
        assert_eq!(switch_of("--shutdown=on"), None);
    }

    #[test]
    fn the_pictures_of_an_icon_that_was_killed_are_taken_away() {
        let dir = std::env::temp_dir().join(format!("ups-gui-sweep-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "ups-gui-icon-online-90-idle-dark.png",
            "ups-gui-icon-none-full-idle-light.png",
            STATUS_FILE,
        ] {
            fs::write(dir.join(name), "x").unwrap();
        }
        sweep(&dir);
        let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|file| file.unwrap().file_name()).collect();
        assert_eq!(left, [STATUS_FILE]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_file_is_written_whole_and_is_the_users_own() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ups-gui-status-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(STATUS_FILE);
        write(&path, b"{\"a\":1}").unwrap();
        write(&path, b"{}").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
