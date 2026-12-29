//! The UPSes plugged into this computer by USB, told from what else is by the ids NUT knows:
//! data/usb.tsv, embedded. The system shows the ids of every device to every user, so no right
//! is needed to look, where the scanner of NUT asks for those of root.

use std::fs;
use std::path::{Path, PathBuf};

/// The embedded table.
const TABLE: &str = include_str!("../../data/usb.tsv");

/// Where the system lists the USB devices.
const DEVICES: &str = "/sys/bus/usb/devices";

/// The drivers that take the ids of a device in ups.conf, to tell it from another UPS.
const TAKE_IDS: [&str; 5] = ["usbhid-ups", "nutdrv_qx", "blazer_usb", "riello_usb", "tripplite_usb"];

/// The drivers of UPSes that do not measure their charge: it is guessed from the voltage.
const GUESS_CHARGE: [&str; 2] = ["nutdrv_qx", "blazer_usb"];

/// The longest name of a device shown.
const MAX_NAME: usize = 60;

// ---------------------------
//   Device
// ---------------------------
/// A UPS plugged in by USB, or one that could be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The ids of its maker and of its product, "0665:5161".
    pub id: &'static str,
    /// The NUT driver for it.
    pub driver: &'static str,
    /// What it calls itself; its ids when it has no name.
    pub name: String,
}

// ---------------------------
//   Device impl
// ---------------------------
impl Device {
    /// The device with those ids, "0665:5161"; None for ids NUT does not know as a UPS.
    pub fn of(id: &str) -> Option<Self> {
        TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .find(|(known, _)| *known == id)
            .map(|(id, driver)| Self {
                id,
                driver,
                name: format!("UPS {id}"),
            })
    }

    /// The ids of the maker and of the product, where its driver takes them.
    pub fn ids(&self) -> Option<(&'static str, &'static str)> {
        self.id.split_once(':').filter(|_| TAKE_IDS.contains(&self.driver))
    }

    /// Whether its charge is a guess of the driver.
    pub fn guesses_charge(&self) -> bool {
        GUESS_CHARGE.contains(&self.driver)
    }
}

// ---------------------------
//   connected
// ---------------------------
/// The ids of every device plugged into this computer by USB, in the order of their places: for
/// a UPS NUT does not know.
pub fn ids_connected() -> Vec<String> {
    folders_in(Path::new(DEVICES))
        .iter()
        .filter_map(|folder| id_of(folder))
        .collect()
}

/// The UPSes plugged into this computer by USB.
pub fn connected() -> Vec<Device> {
    connected_in(Path::new(DEVICES))
}

/// The UPSes among the devices a folder lists, in the order of their places.
fn connected_in(devices: &Path) -> Vec<Device> {
    let mut found: Vec<Device> = Vec::new();
    for folder in folders_in(devices) {
        let Some(mut device) = id_of(&folder).and_then(|id| Device::of(&id)) else {
            continue;
        };
        // Two of the same kind are one line in ups.conf: which is which is for who writes it.
        if found.iter().any(|other| other.id == device.id) {
            continue;
        }
        if let Some(name) = name(&read(&folder, "manufacturer"), &read(&folder, "product")) {
            device.name = name;
        }
        found.push(device);
    }
    found
}

/// The folders of the devices, in the order of their places.
fn folders_in(devices: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(devices) else {
        return Vec::new();
    };
    let mut folders: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    folders.sort();
    folders
}

/// The ids of the device of a folder, "0665:5161"; None for a folder that is a part of one.
fn id_of(folder: &Path) -> Option<String> {
    let (vendor, product) = (read(folder, "idVendor"), read(folder, "idProduct"));
    (!vendor.is_empty()).then(|| format!("{vendor}:{product}"))
}

/// What a file of a device says, on one line; nothing when it is not there.
fn read(folder: &Path, file: &str) -> String {
    let text = fs::read(folder.join(file)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of a device from what it says of its maker and of itself, which may be the same.
fn name(maker: &str, product: &str) -> Option<String> {
    let name = if product.to_lowercase().starts_with(&maker.to_lowercase()) {
        product.to_string()
    } else {
        format!("{maker} {product}")
    };
    // It is shown among other words, and some places read a tag as markup.
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>".contains(*c))
        .take(MAX_NAME)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_plain_ids_and_a_plain_driver() {
        // They go in the files of NUT, written by root.
        let mut rows = 0;
        for line in TABLE.lines().filter(|line| !line.starts_with('#')) {
            let (id, driver) = line.split_once('\t').unwrap();
            let (vendor, product) = id.split_once(':').unwrap();
            for part in [vendor, product] {
                assert!(part.len() == 4 && part.chars().all(|c| c.is_ascii_hexdigit()), "{line}");
            }
            assert!(
                driver.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)),
                "{line}"
            );
            rows += 1;
        }
        assert!(rows > 100, "only {rows} rows");
    }

    #[test]
    fn a_ups_is_told_from_what_else_is_plugged_in() {
        let base = std::env::temp_dir().join(format!("ups-gui-usb-test-{}", std::process::id()));
        let plug = |place: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(base.join(place)).unwrap();
            for (file, text) in files {
                fs::write(base.join(place).join(file), format!("{text}\n")).unwrap();
            }
        };
        plug("1-0:1.0", &[]);
        plug("1-1", &[("idVendor", "0627"), ("idProduct", "0001"), ("product", "Tablet")]);
        let ups = [("idVendor", "0665"), ("idProduct", "5161")];
        plug("1-4", &ups);
        plug("1-4", &[("manufacturer", "HID UPS"), ("product", "HID UPS")]);
        plug("1-5", &ups);
        plug("2-1", &[("idVendor", "051d"), ("idProduct", "0002")]);
        plug(
            "2-1",
            &[("manufacturer", "American Power"), ("product", "Back-UPS  700\u{7}")],
        );
        let found = connected_in(&base);
        fs::remove_dir_all(&base).unwrap();
        let found: Vec<_> = found.iter().map(|d| (d.id, d.driver, d.name.as_str())).collect();
        assert_eq!(
            found,
            [
                ("0665:5161", "nutdrv_qx", "HID UPS"),
                ("051d:0002", "usbhid-ups", "American Power Back-UPS 700"),
            ]
        );
        assert_eq!(connected_in(&base), []);
    }

    #[test]
    fn only_the_drivers_that_take_the_ids_are_given_them() {
        let qx = Device::of("0665:5161").unwrap();
        assert_eq!((qx.ids(), qx.guesses_charge()), (Some(("0665", "5161")), true));
        let powerware = Device::of("0592:0002").unwrap();
        assert_eq!((powerware.ids(), powerware.guesses_charge()), (None, false));
        assert_eq!(powerware.name, "UPS 0592:0002");
        assert_eq!(Device::of("0627:0001"), None);
        assert_eq!(Device::of("# vendor:product"), None);
    }
}
