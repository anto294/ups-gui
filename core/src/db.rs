//! The UPS models Network UPS Tools knows: data/models.tsv, embedded.
//!
//! scripts/update-db.py writes that table from NUT's hardware compatibility list and its devices
//! dumps library. Here it names the model of a UPS that does not name itself, and gives what the
//! UPS does not report: its nominal power, and an estimate of the runtime from one read on a
//! device of the same model.

use std::sync::LazyLock;

use crate::nut::UpsData;

/// The embedded table.
const TABLE: &str = include_str!("../../data/models.tsv");

/// The columns of a row.
const COLUMNS: usize = 14;

/// The score from which a model is offered as a candidate: at least the USB ids, or the name.
const CANDIDATE_SCORE: u32 = 10;

/// The score from which the best candidate is taken without asking: the USB ids, and enough of
/// what tells the models that share them apart.
const CONFIDENT_SCORE: u32 = 30;

/// How many candidates are offered.
const MAX_CANDIDATES: usize = 12;

/// The load, in percent, an estimate of the runtime never goes below: near no load the runtime
/// depends on what the UPS itself draws.
const MIN_LOAD: f64 = 5.0;

/// How far above the runtime read on a device an estimate may go. A lighter load lasts longer,
/// but by how much depends on the battery: too long an estimate is the dangerous mistake.
const MAX_SCALE: f64 = 3.0;

/// The fewest letters and digits of a model name that tell a model by themselves; a shorter one
/// ("500", "1000") counts only together with the maker.
const TELLING_NAME: usize = 6;

/// Every model of the table.
static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| TABLE.lines().filter_map(Model::parse).collect());

// ---------------------------
//   Sample
// ---------------------------
/// A runtime read on a device of a model, with the load and the charge it was read at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Seconds of runtime.
    pub runtime: f64,
    /// Percent of load.
    pub load: f64,
    /// Percent of charge.
    pub charge: f64,
}

// ---------------------------
//   Model
// ---------------------------
/// One model of the table. A text the table lacks is empty, a number None.
// The model of a Model is its name as its maker writes it: no better word for the field.
#[allow(clippy::struct_field_names)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// The maker.
    pub manufacturer: String,
    /// The model.
    pub model: String,
    /// The NUT driver for it.
    pub driver: String,
    /// NUT's support level, 1 to 5; 0 when the compatibility list does not have the model.
    pub level: u8,
    /// The USB vendor id, four hexadecimal digits.
    pub vendorid: String,
    /// The USB product id, four hexadecimal digits.
    pub productid: String,
    /// The nominal apparent power, in VA.
    pub power_va: Option<f64>,
    /// The nominal real power, in W.
    pub power_w: Option<f64>,
    /// The nominal battery voltage, in V.
    pub battery_v: Option<f64>,
    /// The nominal output current, in A.
    pub current_a: Option<f64>,
    /// The firmware family the device reports.
    pub firmware: String,
    /// A runtime read on a device of this model.
    pub sample: Option<Sample>,
}

// ---------------------------
//   Model impl
// ---------------------------
impl Model {
    /// A row of the table; None for a comment or a row that is not one.
    fn parse(line: &str) -> Option<Self> {
        if line.starts_with('#') {
            return None;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != COLUMNS || fields[0].is_empty() || fields[1].is_empty() {
            return None;
        }
        let number = |i: usize| fields[i].parse::<f64>().ok();
        let sample = match (number(11), number(12), number(13)) {
            (Some(runtime), Some(load), Some(charge)) => Some(Sample { runtime, load, charge }),
            _ => None,
        };
        Some(Self {
            manufacturer: fields[0].to_string(),
            model: fields[1].to_string(),
            driver: fields[2].to_string(),
            level: fields[3].parse().unwrap_or(0),
            vendorid: fields[4].to_string(),
            productid: fields[5].to_string(),
            power_va: number(6),
            power_w: number(7),
            battery_v: number(8),
            current_a: number(9),
            firmware: fields[10].to_string(),
            sample,
        })
    }

    /// The maker and the model: what the settings store and the window shows.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{} {}", self.manufacturer, self.model)
    }

    /// How well the model fits what a UPS reports: its own name counts most, then the USB ids,
    /// then what tells apart the models that share them.
    fn score(&self, data: &UpsData) -> u32 {
        let text = |a: &str, b: &str| data.get(a).or(data.get(b)).unwrap_or("").trim().to_lowercase();
        let same_number = |key: &str, ours: Option<f64>| match (data.number(key), ours) {
            (Some(theirs), Some(ours)) => (theirs - ours).abs() < 0.05,
            _ => false,
        };
        let mut score = 0;
        // A name this table gave the reading (complete) is not one the UPS reports.
        let model = letters(&text("device.model", "ups.model"));
        if !data.is_estimated("device.model") && !model.is_empty() && model == letters(&self.model) {
            let same_maker = letters(&text("device.mfr", "ups.mfr")) == letters(&self.manufacturer);
            if same_maker {
                score += 120;
            } else if model.len() >= TELLING_NAME {
                score += 100;
            }
        }
        if !self.vendorid.is_empty()
            && text("ups.vendorid", "driver.parameter.vendorid") == self.vendorid
            && text("ups.productid", "driver.parameter.productid") == self.productid
        {
            score += 10;
        }
        if score == 0 {
            return 0;
        }
        if text("driver.name", "driver.name") == self.driver.to_lowercase() {
            score += 5;
        }
        if !self.firmware.is_empty() && text("ups.firmware.aux", "ups.firmware.aux") == self.firmware.to_lowercase() {
            score += 10;
        }
        if same_number("output.current.nominal", self.current_a) {
            score += 8;
        }
        if same_number("battery.voltage.nominal", self.battery_v) {
            score += 3;
        }
        score
    }
}

// ---------------------------
//   letters
// ---------------------------
/// The letters and digits of a name, in lower case: what two spellings of one model share.
fn letters(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

// ---------------------------
//   candidates
// ---------------------------
/// The models that fit what a UPS reports, the best first, each with its score.
fn scored(data: &UpsData) -> Vec<(u32, &'static Model)> {
    let mut found: Vec<(u32, &Model)> = MODELS
        .iter()
        .map(|m| (m.score(data), m))
        .filter(|(score, _)| *score >= CANDIDATE_SCORE)
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name().cmp(&b.1.name())));
    // One model may be in the table once per driver: the best fitting row stands for it.
    let mut names = Vec::new();
    found.retain(|(_, m)| {
        let name = m.name();
        let first = !names.contains(&name);
        names.push(name);
        first
    });
    found.truncate(MAX_CANDIDATES);
    found
}

/// The models to offer for a UPS, the best first.
pub fn candidates(data: &UpsData) -> Vec<&'static Model> {
    scored(data).into_iter().map(|(_, m)| m).collect()
}

// ---------------------------
//   search
// ---------------------------
/// The models whose name has every word typed, each name once, in the order of the table; none
/// for an empty search.
pub fn search(words: &str, limit: usize) -> Vec<&'static Model> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<&Model> = MODELS
        .iter()
        .filter(|m| {
            let name = m.name().to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .collect();
    // The table is sorted by name: the rows of one model, one per driver, follow each other.
    found.dedup_by_key(|m| m.name());
    found.truncate(limit);
    found
}

// ---------------------------
//   names
// ---------------------------
/// The name of every model of the table, each once, in the order of the table.
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = MODELS.iter().map(Model::name).collect();
    names.dedup();
    names
}

// ---------------------------
//   resolve
// ---------------------------
/// The model of a UPS: the one chosen in the settings by name, or with no choice the best
/// candidate, when it fits well and no other fits as well.
pub fn resolve(data: &UpsData, chosen: &str) -> Option<&'static Model> {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        let fitting = scored(data).into_iter().map(|(_, m)| m).find(|m| m.name() == chosen);
        return fitting.or_else(|| MODELS.iter().find(|m| m.name() == chosen));
    }
    let found = scored(data);
    match found.as_slice() {
        [(best, model), rest @ ..] if *best >= CONFIDENT_SCORE && !rest.first().is_some_and(|(next, _)| next >= best) => {
            Some(model)
        }
        _ => None,
    }
}

// ---------------------------
//   complete
// ---------------------------
/// Adds to a reading what its model gives and the UPS does not: the maker and the model, the
/// nominal power, and an estimate of the runtime. What is added is named in `data.estimated`,
/// so that the interface can tell it from what the UPS reports.
pub fn complete(data: &mut UpsData, chosen: &str) {
    let model = resolve(data, chosen);
    let has = |data: &UpsData, key: &str| data.get(key).is_some_and(|v| !v.trim().is_empty());

    if let Some(model) = model {
        data.database = Some(model.name());
        if !has(data, "device.model") && !has(data, "ups.model") {
            data.add("device.mfr", model.manufacturer.clone());
            data.add("device.model", model.model.clone());
        }
    }

    // The nominal power: the model's, or the nominal output current times the nominal voltage.
    if !has(data, "ups.power.nominal") && !has(data, "ups.realpower.nominal") {
        let computed = match (data.number("output.current.nominal"), data.number("output.voltage.nominal")) {
            (Some(a), Some(v)) if a > 0.0 && v > 0.0 => Some(a * v),
            _ => None,
        };
        if let Some(w) = model.and_then(|m| m.power_w) {
            data.add("ups.realpower.nominal", format!("{w:.0}"));
        }
        if let Some(va) = model.and_then(|m| m.power_va).or(computed) {
            data.add("ups.power.nominal", format!("{va:.0}"));
        }
    }

    // The runtime: the one read on a device of the model, scaled to this load and this charge.
    if !has(data, "battery.runtime") {
        let sample = model.and_then(|m| m.sample);
        if let (Some(sample), Some(load), Some(charge)) = (sample, data.number("ups.load"), data.number("battery.charge")) {
            let lighter = (sample.load / load.max(MIN_LOAD)).min(MAX_SCALE);
            let runtime = sample.runtime * lighter * (charge / sample.charge).min(1.0);
            data.add("battery.runtime", format!("{:.0}", runtime.max(0.0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reading with those variables.
    fn reading(vars: &[(&str, &str)]) -> UpsData {
        let mut data = UpsData::default();
        for (key, value) in vars {
            data.vars.insert((*key).into(), (*value).into());
        }
        data
    }

    /// What a PowerWalker on the Voltronic-QS protocol reports: no name, and USB ids many models share.
    fn nameless() -> UpsData {
        reading(&[
            ("ups.vendorid", "0665"),
            ("ups.productid", "5161"),
            ("driver.name", "nutdrv_qx"),
            ("ups.firmware.aux", "PM-H"),
            ("output.current.nominal", "6.0"),
            ("output.voltage.nominal", "230"),
            ("battery.voltage.nominal", "24.0"),
            ("battery.charge", "100"),
            ("ups.load", "11"),
        ])
    }

    #[test]
    fn the_table_is_read_whole() {
        let rows = TABLE.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).count();
        assert_eq!(MODELS.len(), rows);
        assert!(rows > 1000);
        assert!(MODELS.iter().any(|m| m.sample.is_some() && m.power_w.is_some()));
    }

    #[test]
    fn a_nameless_ups_is_told_apart_by_what_it_reports() {
        let mut data = nameless();
        assert_eq!(candidates(&data)[0].name(), "PowerWalker VI 1500 CSW IEC");
        assert_eq!(resolve(&data, "").unwrap().name(), "PowerWalker VI 1500 CSW IEC");
        complete(&mut data, "");
        assert_eq!(data.model(), "PowerWalker VI 1500 CSW IEC");
        assert_eq!(data.database.as_deref(), Some("PowerWalker VI 1500 CSW IEC"));
        // 6 A at 230 V.
        assert_eq!(data.get("ups.power.nominal"), Some("1380"));
        assert!(data.estimated.contains("device.model") && data.estimated.contains("ups.power.nominal"));

        // The USB ids alone fit too many models to pick one.
        let bare = reading(&[("ups.vendorid", "0665"), ("ups.productid", "5161")]);
        assert!(candidates(&bare).len() > 1);
        assert!(resolve(&bare, "").is_none());
    }

    #[test]
    fn a_chosen_model_gives_power_and_runtime_and_what_the_ups_reports_stays() {
        let chosen = MODELS.iter().find(|m| m.sample.is_some() && m.power_w.is_some()).unwrap();
        let sample = chosen.sample.unwrap();
        let mut data = reading(&[("ups.load", "50"), ("battery.charge", "100")]);
        complete(&mut data, &chosen.name());
        let expected = sample.runtime * (sample.load / 50.0) * (100.0 / sample.charge);
        assert_eq!(data.number("battery.runtime"), Some(expected.round()));
        assert!(data.estimated.contains("battery.runtime"));
        assert_eq!(data.number("ups.realpower.nominal"), chosen.power_w);

        let mut data = reading(&[
            ("battery.runtime", "600"),
            ("ups.model", "Mine"),
            ("ups.load", "50"),
            ("battery.charge", "100"),
        ]);
        complete(&mut data, &chosen.name());
        assert_eq!(data.get("battery.runtime"), Some("600"));
        assert_eq!(data.model(), "Mine");
        assert!(!data.estimated.contains("battery.runtime"));
    }

    #[test]
    fn an_estimate_stays_near_what_was_read_and_a_short_name_needs_its_maker() {
        let chosen = MODELS.iter().find(|m| m.sample.is_some_and(|s| s.load >= 20.0)).unwrap();
        let sample = chosen.sample.unwrap();
        // At almost no load the estimate is capped, not twenty times what was read.
        let mut data = reading(&[("ups.load", "1"), ("battery.charge", "100")]);
        complete(&mut data, &chosen.name());
        assert_eq!(data.number("battery.runtime"), Some((sample.runtime * MAX_SCALE).round()));

        // "1000" alone names no model; with its maker it does.
        let short = MODELS.iter().find(|m| letters(&m.model).len() < TELLING_NAME).unwrap();
        let alone = reading(&[("ups.model", &short.model)]);
        assert_eq!(candidates(&alone).len(), 0);
        let named = reading(&[("ups.model", &short.model), ("ups.mfr", &short.manufacturer)]);
        assert_eq!(candidates(&named)[0].name(), short.name());
        // A model in the table once per driver is offered once, and is no rival of itself.
        let offered: Vec<String> = candidates(&named).iter().map(|m| m.name()).collect();
        assert_eq!(offered.iter().filter(|n| **n == short.name()).count(), 1);
        assert_eq!(resolve(&named, "").unwrap().name(), short.name());
    }

    #[test]
    fn search_wants_every_word() {
        assert!(search("powerwalker 1500 csw", 5).iter().any(|m| m.model == "VI 1500 CSW IEC"));
        assert_eq!(search("", 5).len(), 0);
        assert_eq!(search("no such model anywhere", 5).len(), 0);
        assert_eq!(search("apc", 3).len(), 3);
    }
}
