//! The battery icons of the desktop itself, for the minimal look: those it shows for the battery of
//! a laptop, in the colours of its panel. They are asked for by name, and the desktop draws them.
//! Where it is not known to have them, the icon is drawn here: see `icon`.

use std::path::{Path, PathBuf};

use crate::nut::{Level, UpsData};

/// Where the icons are looked for when the environment does not say.
const DATA_DIRS: &str = "/usr/local/share:/usr/share";

// ---------------------------
//   Icons
// ---------------------------
/// The icons of a desktop, with the names it gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icons {
    /// Breeze, of KDE Plasma; whether it has those with the leaf of the power saver too.
    Breeze {
        /// The leaf is of newer versions.
        leaf: bool,
    },
    /// Adwaita, of GNOME: the themes of the other distributions fall back on it.
    Adwaita,
}

// ---------------------------
//   Icons impl
// ---------------------------
impl Icons {
    /// The icons of the desktop in use; None for one that is not known to have them.
    pub fn of_desktop() -> Option<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let dirs = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
        let dirs: Vec<PathBuf> = std::env::split_paths(dirs.as_deref().unwrap_or(DATA_DIRS)).collect();
        Self::among(&desktop, |file| dirs.iter().any(|dir| dir.join("icons").join(file).exists()))
    }

    /// The icons of a desktop by its name, when their files are there.
    fn among(desktop: &str, there: impl Fn(&Path) -> bool) -> Option<Self> {
        let there = |file: &str| there(Path::new(file));
        let is = |name: &str| desktop.split(':').any(|part| part.eq_ignore_ascii_case(name));
        if is("KDE") && there("breeze/status/22/battery-080.svg") {
            let leaf = there("breeze/status/22/battery-080-profile-powersave.svg");
            return Some(Self::Breeze { leaf });
        }
        (is("GNOME") && there("Adwaita/symbolic/status/battery-level-80-symbolic.svg")).then_some(Self::Adwaita)
    }

    /// The name of the icon for a reading, None for a UPS that cannot be reached. `saving` is
    /// whether the power saver is held. As on a laptop the battery has its bolt, or its plug, for
    /// as long as there is power, charging or not.
    pub fn name(self, reading: Option<&UpsData>, saving: bool) -> String {
        let Some(data) = reading else {
            return self.symbolic("battery-missing");
        };
        if data.level() == Level::Unprotected {
            return self.symbolic("dialog-warning");
        }
        // The icons go by tens. A charge the UPS does not give is drawn full.
        let tens = (u32::from(data.charge_percent().unwrap_or(100)) + 5) / 10 * 10;
        let mains = data.has_flag("OL") && !data.has_flag("OB");
        match self {
            Self::Breeze { leaf } => {
                let charging = if mains { "-charging" } else { "" };
                let profile = if leaf && saving { "-profile-powersave" } else { "" };
                format!("battery-{tens:03}{charging}{profile}")
            }
            Self::Adwaita => {
                let charging = match (mains, tens) {
                    (true, 100) => "-charged",
                    (true, _) => "-charging",
                    (false, _) => "",
                };
                format!("battery-level-{tens}{charging}-symbolic")
            }
        }
    }

    /// A name both have, in the form each gives to the icons of a single colour.
    fn symbolic(self, name: &str) -> String {
        match self {
            Self::Breeze { .. } => name.to_string(),
            Self::Adwaita => format!("{name}-symbolic"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(status: &str, charge: &str) -> UpsData {
        let mut data = UpsData::default();
        data.vars.insert("ups.status".into(), status.into());
        data.vars.insert("battery.charge".into(), charge.into());
        data
    }

    #[test]
    fn the_icons_are_those_of_the_desktop_in_use_where_it_has_them() {
        let all = |_: &Path| true;
        assert_eq!(Icons::among("KDE", all), Some(Icons::Breeze { leaf: true }));
        assert_eq!(Icons::among("ubuntu:GNOME", all), Some(Icons::Adwaita));
        assert_eq!(Icons::among("XFCE", all), None);
        assert_eq!(Icons::among("", all), None);
        assert_eq!(Icons::among("KDE", |_| false), None);
        let older = |file: &Path| !file.to_string_lossy().contains("powersave");
        assert_eq!(Icons::among("KDE", older), Some(Icons::Breeze { leaf: false }));
    }

    #[test]
    fn a_reading_has_the_icon_a_laptop_would_have() {
        let breeze = Icons::Breeze { leaf: true };
        let named = |icons: Icons, status, charge, saving| icons.name(Some(&data(status, charge)), saving);
        assert_eq!(named(breeze, "OL", "100", false), "battery-100-charging");
        assert_eq!(named(breeze, "OB DISCHRG", "84", false), "battery-080");
        assert_eq!(named(breeze, "OB DISCHRG", "85", true), "battery-090-profile-powersave");
        assert_eq!(named(Icons::Breeze { leaf: false }, "OB", "3", true), "battery-000");
        assert_eq!(named(breeze, "OL BYPASS", "100", false), "dialog-warning");
        assert_eq!(breeze.name(None, false), "battery-missing");
        assert_eq!(
            named(Icons::Adwaita, "OL", "100", false),
            "battery-level-100-charged-symbolic"
        );
        assert_eq!(
            named(Icons::Adwaita, "OL CHRG", "61", false),
            "battery-level-60-charging-symbolic"
        );
        assert_eq!(named(Icons::Adwaita, "OB LB", "9", true), "battery-level-10-symbolic");
        assert_eq!(Icons::Adwaita.name(None, false), "battery-missing-symbolic");
    }
}
