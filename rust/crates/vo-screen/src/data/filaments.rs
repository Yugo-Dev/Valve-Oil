//! Setting what a Box slot holds, as VO UI's filament dialog does (`components/box/FilamentDialog.tsx` and
//! `FilamentPicker.tsx`): Valve Oil's filament library, read from the copy in QIDI's `filament-0.4.json` format that
//! `vo-services filaments` keeps for QIDI's touchscreen app, and the `SAVE_VARIABLE` lines Save sends. Every printer's
//! target firmware saves QF IDs, so QIDI's numbered list of earlier firmware isn't read. The library is offered as VO
//! UI offers it, without the filaments whose nozzle maximum is above the extruder's `max_temp`. Materials come as families grouped from each filament's `type` alone
//! (PLA with PLA-CF, PLA Aero, and its support under it), brands come Generic first and then A to Z, and each
//! filament is named without the brand and type it repeats. The colors are VO UI's 36 named ones.

use super::i18n::{self, Language};
use super::qbox::Slot;
use super::spoolman::Spool;
use crate::gfx::color::Color;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use std::fmt;

/// The filament library's copy in QIDI's format, which `vo-services filaments` writes whenever the library changes.
pub const DATABASE_PATH: &str = "/home/qidi/printer_data/valve_oil/qidi-filaments.json";

/// What a read of the library's copy found.
#[derive(Debug, PartialEq)]
pub enum LibraryRead {
    /// Its filaments, none when the copy lists none.
    Filaments(Vec<Filament>),
    /// No copy: the printer has no filament library.
    Missing,
    /// A copy that couldn't be read or isn't JSON. The filaments read before stay, as on VO UI.
    Failed,
}

/// Reads the library's copy at `path`, and its modified time.
pub fn read_library(path: &std::path::Path) -> (LibraryRead, Option<std::time::SystemTime>) {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (LibraryRead::Missing, None),
        Err(_) => return (LibraryRead::Failed, None),
    };
    let modified = file.metadata().ok().and_then(|m| m.modified().ok());
    let read = read_database(file).map_or(LibraryRead::Failed, LibraryRead::Filaments);
    (read, modified)
}

/// An entry of the filament library, keyed by its QF filament ID.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub vendor: String,
    /// The nozzle maximum QIDI's flows heat to, `int(nozzle_temperature[1])`, when that reads.
    pub nozzle_max: Option<i64>,
    /// Drying on the bed: the temperature in °C (`filament_dev_chamber_drying_bed_temperature`) and the time in hours
    /// (`filament_dev_chamber_drying_time`), when they read.
    pub bed_dry: Option<f64>,
    pub bed_dry_hours: Option<f64>,
}

impl Filament {
    /// Whether an extruder with this `max_temp` reaches the filament's nozzle maximum. Without either, it does.
    pub fn reaches(&self, max_temp: Option<f64>) -> bool {
        match (self.nozzle_max, max_temp) {
            (Some(nozzle), Some(max)) => nozzle as f64 <= max,
            _ => true,
        }
    }
}

/// `parseQidiFilamentDatabase`, reading only the fields it keeps: the file carries every slicer setting of each
/// filament, which would cost the screen memory it doesn't have to hold as a whole.
pub fn parse_database(text: &str) -> Option<Vec<Filament>> {
    let mut de = serde_json::Deserializer::from_str(text);
    let list = (&mut de).deserialize_map(Entries).ok()?;
    de.end().ok()?;
    Some(list)
}

/// [`parse_database`] streamed from the file, which is about half a megabyte: only the fields kept are ever held.
pub fn read_database(file: impl std::io::Read) -> Option<Vec<Filament>> {
    let mut de = serde_json::Deserializer::from_reader(std::io::BufReader::with_capacity(16 * 1024, file));
    let list = (&mut de).deserialize_map(Entries).ok()?;
    de.end().ok()?;
    Some(list)
}

struct Entries;

impl<'de> Visitor<'de> for Entries {
    type Value = Vec<Filament>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an object of filaments")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Vec<Filament>, M::Error> {
        let mut out = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            let entry: Entry = map.next_value()?;
            if let Some(id) = entry.id.filter(|id| valid_id(id)) {
                out.push(Filament {
                    id,
                    name,
                    kind: entry.kind.unwrap_or_default(),
                    vendor: entry.vendor.unwrap_or_default(),
                    nozzle_max: entry.nozzle_max,
                    bed_dry: entry.bed_dry,
                    bed_dry_hours: entry.bed_dry_hours,
                });
            }
        }
        Ok(out)
    }
}

/// QF IDs: capitals then digits (`/^[A-Z]+\d+$/`).
fn valid_id(id: &str) -> bool {
    let letters = id.bytes().take_while(u8::is_ascii_uppercase).count();
    letters > 0 && letters < id.len() && id.bytes().skip(letters).all(|b| b.is_ascii_digit())
}

#[derive(Default)]
struct Entry {
    id: Option<String>,
    kind: Option<String>,
    vendor: Option<String>,
    nozzle_max: Option<i64>,
    bed_dry: Option<f64>,
    bed_dry_hours: Option<f64>,
}

/// A drying value's first element, a number or number text (`["70"]`, `["12.0"]`).
fn first_number(v: serde_json::Value) -> Option<f64> {
    let n = match v.as_array()?.first()? {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    (n.is_finite() && n > 0.0).then_some(n)
}

/// `int(nozzle_temperature[1])` as Python reads it: a whole number, a float cut to one, or whole-number text.
fn nozzle_max(v: serde_json::Value) -> Option<i64> {
    match v.as_array()?.get(1)? {
        serde_json::Value::Number(n) => {
            n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f.trunc() as i64))
        }
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

impl<'de> serde::Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Entry, D::Error> {
        d.deserialize_any(EntryVisitor)
    }
}

struct EntryVisitor;

/// A string field as `String(value)`; anything else is kept only when it is text.
fn text_of(v: serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

impl<'de> Visitor<'de> for EntryVisitor {
    type Value = Entry;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a filament")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Entry, M::Error> {
        let mut e = Entry::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                // Only a string ID counts (`typeof entry.filament_id === 'string'`).
                "filament_id" => {
                    e.id = match map.next_value::<serde_json::Value>()? {
                        serde_json::Value::String(s) => Some(s),
                        _ => None,
                    }
                }
                "type" => e.kind = text_of(map.next_value()?),
                "filament_vendor" => e.vendor = text_of(map.next_value()?),
                "nozzle_temperature" => e.nozzle_max = nozzle_max(map.next_value()?),
                "filament_dev_chamber_drying_bed_temperature" => e.bed_dry = first_number(map.next_value()?),
                "filament_dev_chamber_drying_time" => e.bed_dry_hours = first_number(map.next_value()?),
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(e)
    }

    // Anything that isn't an object has no filament.
    fn visit_unit<E>(self) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_bool<E>(self, _: bool) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_i64<E>(self, _: i64) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_u64<E>(self, _: u64) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_f64<E>(self, _: f64) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_str<E>(self, _: &str) -> Result<Entry, E> {
        Ok(Entry::default())
    }
    fn visit_seq<S: serde::de::SeqAccess<'de>>(self, mut seq: S) -> Result<Entry, S::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Entry::default())
    }
}

/// VO UI's `FILAMENT_PALETTE` (`components/box/filament-palette.ts`): 36 filament colors that stay apart on the
/// touchscreen, red round to pink, the pastels in the same order, earth tones, then white to black. Each has VO UI's
/// English name (`box.colors.*`), translated through `data/i18n.rs`.
pub const PALETTE: [(u32, &str); 36] = [
    (0x8B1E2B, "Burgundy"),
    (0xE5484D, "Red"),
    (0xFF6F61, "Coral"),
    (0xFF7A1A, "Orange"),
    (0xB87333, "Copper"),
    (0x8B5A3C, "Brown"),
    (0xD4A82A, "Gold"),
    (0xF5C542, "Yellow"),
    (0xC7D93A, "Lime"),
    (0x556B2F, "Olive"),
    (0x39FF14, "Neon green"),
    (0x30A46C, "Green"),
    (0x2EC4B6, "Teal"),
    (0x0E4D64, "Petrol"),
    (0x4CC9F0, "Sky blue"),
    (0x2F6BFF, "Blue"),
    (0x2E3A8C, "Navy"),
    (0x7B5CE5, "Violet"),
    (0xB24BD6, "Purple"),
    (0xE5007E, "Magenta"),
    (0xE46FA8, "Pink"),
    (0xF2A1A1, "Rose"),
    (0xFFF3B0, "Pastel yellow"),
    (0xCDEAC0, "Pastel green"),
    (0xA0E7D0, "Mint"),
    (0xBDE0FE, "Baby blue"),
    (0xC9B6FF, "Lavender"),
    (0xFFC8DD, "Pastel pink"),
    (0xE8D9B5, "Beige"),
    (0xC9A27A, "Tan"),
    (0x4A2F1F, "Dark brown"),
    (0xFFFFFF, "White"),
    (0xC8CCD2, "Light gray"),
    (0x8A8F98, "Gray"),
    (0x33373D, "Charcoal"),
    (0x000000, "Black"),
];

/// A palette color's English name. A color outside the palette, such as one read from a spool tag or one the earlier
/// palette had, has none and shows as custom with its hex code.
pub fn color_name(c: Color) -> Option<&'static str> {
    PALETTE.iter().find(|(hex, _)| Color::hex(*hex) == c).map(|(_, name)| *name)
}

/// Families in the order people reach for them. A family QIDI adds later goes after these, A to Z.
pub const FAMILY_ORDER: [&str; 12] =
    ["PLA", "PETG", "ABS", "ASA", "TPU", "PA", "PC", "PET", "PPS", "PPA", "PEBA", "PVA"];

/// A type's family: the text before its first `-`, with every nylon (`PA<n>`, `PAHT`, `UltraPA`) in PA. PLA-CF is
/// PLA, PC-ABS-FR is PC, and a support type (`-S`) is in the family of what it supports.
pub fn family_of(kind: &str) -> &str {
    let base = kind.split('-').next().unwrap_or(kind);
    let upper = base.to_ascii_uppercase();
    let numbered = upper.strip_prefix("PA").is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()));
    if numbered || upper == "PAHT" || upper == "ULTRAPA" {
        "PA"
    } else {
        base
    }
}

/// A support filament's type, such as `PLA-S`.
pub fn is_support(kind: &str) -> bool {
    kind.ends_with("-S")
}

/// The families the database offers: [`FAMILY_ORDER`]'s first, then any others A to Z.
pub fn families(db: &[Filament]) -> Vec<String> {
    let mut all: Vec<&str> = Vec::new();
    for f in db.iter().filter(|f| !f.kind.is_empty()) {
        let family = family_of(&f.kind);
        if !all.contains(&family) {
            all.push(family);
        }
    }
    let mut out: Vec<String> = FAMILY_ORDER.iter().filter(|f| all.contains(f)).map(|f| f.to_string()).collect();
    let mut rest: Vec<&str> = all.into_iter().filter(|f| !FAMILY_ORDER.contains(f)).collect();
    rest.sort_by(|a, b| name_cmp(a, b));
    out.extend(rest.into_iter().map(String::from));
    out
}

/// A family's types: the plain one first, then by how many filaments each has, then support last.
pub fn types(db: &[Filament], family: &str) -> Vec<String> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for f in db.iter().filter(|f| !f.kind.is_empty() && family_of(&f.kind) == family) {
        match counts.iter_mut().find(|(k, _)| *k == f.kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((&f.kind, 1)),
        }
    }
    let rank = |t: &str| {
        if t == family {
            0
        } else if is_support(t) {
            2
        } else {
            1
        }
    };
    counts.sort_by(|a, b| rank(a.0).cmp(&rank(b.0)).then(b.1.cmp(&a.1)).then_with(|| name_cmp(a.0, b.0)));
    counts.into_iter().map(|(k, _)| k.to_string()).collect()
}

/// A type's name in its family: `PLA-AERO` reads PLA Aero and `PLA-S` Support. Where the family has several supports,
/// each names what it supports unless that's the family itself (`PA-S` Support, `PAHT-S` PAHT Support), as VO UI does.
pub fn type_label(db: &[Filament], kind: &str, language: Language) -> String {
    if let Some(prefix) = kind.strip_suffix("-S") {
        let family = family_of(kind);
        let supports = types(db, family).iter().filter(|t| is_support(t)).count();
        return match (supports > 1 && prefix != family, language) {
            (false, _) => i18n::text(language, "Support").to_string(),
            (true, Language::Hungarian) => format!("{prefix} támasz"),
            (true, Language::Chinese) => format!("{prefix} 支撑"),
            (true, Language::Japanese) => format!("{prefix} サポート"),
            (true, Language::English) => format!("{prefix} Support"),
            (true, Language::Russian) => format!("Поддержка {prefix}"),
        };
    }
    match kind.strip_suffix("-AERO") {
        Some(base) => format!("{base} Aero"),
        None => kind.to_string(),
    }
}

/// Names compared as `localeCompare` closely enough for brands and types: case-insensitive first, then by case.
fn name_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// The brands making a type: Generic first, then the rest A to Z.
pub fn brands(db: &[Filament], kind: &str) -> Vec<String> {
    let mut all: Vec<&str> = Vec::new();
    for f in db.iter().filter(|f| f.kind == kind && !f.vendor.is_empty()) {
        if !all.contains(&f.vendor.as_str()) {
            all.push(&f.vendor);
        }
    }
    let generic = all.contains(&"Generic");
    let mut rest: Vec<&str> = all.into_iter().filter(|v| *v != "Generic").collect();
    rest.sort_by(|a, b| name_cmp(a, b));
    generic.then_some("Generic").into_iter().chain(rest).map(String::from).collect()
}

/// The filaments a brand makes of a type; offered as a choice only when there are several.
pub fn filaments<'a>(db: &'a [Filament], kind: &str, brand: Option<&str>) -> Vec<&'a Filament> {
    db.iter().filter(|f| f.kind == kind && Some(f.vendor.as_str()) == brand).collect()
}

/// The filament a type choice lands on: the brand's when it makes that type, else Generic's, else QIDI's, else the
/// first.
pub fn pick_type<'a>(db: &'a [Filament], kind: &str, brand: Option<&str>) -> Option<&'a Filament> {
    let same: Vec<&Filament> = db.iter().filter(|f| f.kind == kind).collect();
    same.iter()
        .find(|f| Some(f.vendor.as_str()) == brand)
        .or_else(|| same.iter().find(|f| f.vendor == "Generic"))
        .or_else(|| same.iter().find(|f| f.vendor == "QIDI"))
        .or_else(|| same.first())
        .copied()
}

/// The filament a family choice lands on: its first type's, as [`pick_type`] picks it.
pub fn pick_family<'a>(db: &'a [Filament], family: &str, brand: Option<&str>) -> Option<&'a Filament> {
    pick_type(db, types(db, family).first()?, brand)
}

/// `pickVendor`: the brand's first filament of the type.
pub fn pick_brand<'a>(db: &'a [Filament], kind: &str, brand: &str) -> Option<&'a Filament> {
    db.iter().find(|f| f.kind == kind && f.vendor == brand)
}

/// `shortName`: a filament's name without its brand in front.
pub fn short_name(f: &Filament) -> &str {
    if !f.vendor.is_empty() {
        if let Some(rest) = f.name.strip_prefix(f.vendor.as_str()).and_then(|r| r.strip_prefix(' ')) {
            return rest;
        }
    }
    &f.name
}

/// A filament's name under its brand and type, without the two it repeats: QIDI PLA Matte Basic reads Matte Basic,
/// Bambu PLA stays PLA, and Creality CR-PLA Fluo reads CR-PLA Fluo.
pub fn product_label(f: &Filament) -> &str {
    let short = short_name(f);
    match short.strip_prefix(f.kind.as_str()).and_then(|r| r.strip_prefix(' ')) {
        Some(rest) if !f.kind.is_empty() && !rest.is_empty() => rest,
        _ => short,
    }
}

/// The color as QIDI saves it: six hex digits, upper case.
pub fn hex6(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

/// What the dialog has picked: a filament ID and a color.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Picked {
    pub filament: Option<String>,
    pub color: Option<Color>,
}

/// The lines Save sends for `slot` (FilamentDialog's `save`), joined into one script, or None when nothing changed:
/// the QF ID quoted twice and the color as a one-element list.
pub fn save_script(slot: &Slot, picked: &Picked) -> Option<String> {
    let filament = picked.filament.as_deref()?;
    let i = slot.index;
    let mut lines = Vec::new();
    if Some(filament) != slot.filament_id.as_deref() {
        lines.push(format!("SAVE_VARIABLE VARIABLE=filament_slot{i} VALUE='\"{filament}\"'"));
    }
    if let Some(c) = picked.color.filter(|c| Some(*c) != slot.color) {
        lines.push(format!("SAVE_VARIABLE VARIABLE=color_slot{i} VALUE=\"['{}']\"", hex6(c)));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// What a slot given a Spoolman spool holds (`filament-choices.ts` `spoolFilament`), from the filaments `db` offers:
/// a filament of the spool's material, and the spool's color. The filament is the one the spool's vendor and name
/// make, else the slot's own when it's that material from that vendor, else the vendor's first of that material,
/// else the material's as a type choice lands on it. None when the spool has no material or none in `db` is it, so
/// the slot keeps what it has. Names compare whatever their case.
pub fn spool_filament(db: &[Filament], slot: &Slot, spool: &Spool) -> Option<Picked> {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let material = spool.material.as_deref()?;
    let of_material: Vec<&Filament> = db.iter().filter(|f| same(&f.kind, material)).collect();
    let first = of_material.first()?;
    let by_vendor = |f: &&&Filament| spool.vendor.as_deref().is_some_and(|v| same(&f.vendor, v));
    let named = spool.filament.as_deref().and_then(|name| {
        of_material
            .iter()
            .filter(by_vendor)
            .find(|f| [f.name.as_str(), short_name(f), product_label(f)].iter().any(|n| same(n, name)))
    });
    let own = of_material
        .iter()
        .filter(|f| spool.vendor.is_none() || by_vendor(f))
        .find(|f| slot.filament_id.as_deref() == Some(f.id.as_str()));
    let filament = named
        .or(own)
        .or_else(|| of_material.iter().find(by_vendor))
        .copied()
        .or_else(|| pick_type(db, &first.kind, None))?;
    Some(Picked { filament: Some(filament.id.clone()), color: spool.color })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Vec<Filament> {
        parse_database(
            r#"{
              "QIDI PLA Basic": {"filament_id": "QFA01", "type": "PLA", "filament_vendor": "QIDI", "nozzle_temperature": [190, 230]},
              "QIDI PLA Matte": {"filament_id": "QFA02", "type": "PLA", "filament_vendor": "QIDI", "other": {"deep": [1, {"x": null}]}},
              "QIDI PETG Tough": {"filament_id": "QFB01", "type": "PETG", "filament_vendor": "QIDI"},
              "Polymaker PETG": {"filament_id": "QFB12", "type": "PETG", "filament_vendor": "Polymaker"},
              "Bambu PLA": {"filament_id": "QFA30", "type": "PLA", "filament_vendor": "Bambu"},
              "Generic TPU 95A": {"filament_id": "QFD01", "type": "TPU", "filament_vendor": "Generic"},
              "Bad": {"filament_id": 12, "type": "PLA"},
              "Lower": {"filament_id": "qf1", "type": "PLA"},
              "version": "1.0"
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn database_keeps_valid_ids_only() {
        let d = db();
        assert_eq!(d.len(), 6);
        assert_eq!(
            d[1],
            Filament {
                id: "QFA02".into(),
                name: "QIDI PLA Matte".into(),
                kind: "PLA".into(),
                vendor: "QIDI".into(),
                nozzle_max: None,
                bed_dry: None,
                bed_dry_hours: None,
            }
        );
        assert!(parse_database("[1, 2]").is_none());
    }

    #[test]
    fn nozzle_maximums_read_as_python_int_reads_them() {
        let d = parse_database(
            r#"{
              "A": {"filament_id": "QFA00", "type": "PLA", "nozzle_temperature": [190, 240]},
              "B": {"filament_id": "QFA01", "type": "PLA", "nozzle_temperature": ["190", " 250 "]},
              "C": {"filament_id": "QFA02", "type": "PLA", "nozzle_temperature": [190, 260.7]},
              "D": {"filament_id": "QFA03", "type": "PLA", "nozzle_temperature": [190]},
              "E": {"filament_id": "QFA04", "type": "PLA", "nozzle_temperature": ["190", "hot"]},
              "F": {"filament_id": "QFA05", "type": "PLA"}
            }"#,
        )
        .unwrap();
        let maxes: Vec<Option<i64>> = d.iter().map(|f| f.nozzle_max).collect();
        assert_eq!(maxes, [Some(240), Some(250), Some(260), None, None, None]);
        assert!(d[0].reaches(Some(240.0)));
        assert!(!d[0].reaches(Some(239.0)));
        assert!(d[0].reaches(None));
        assert!(d[3].reaches(Some(100.0)));
    }

    #[test]
    fn bed_drying_values_read_from_the_library() {
        let d = parse_database(
            r#"{
              "QIDI PLA Basic": {"filament_id": "QFA00", "type": "PLA", "filament_dev_chamber_drying_bed_temperature": ["70"], "filament_dev_chamber_drying_time": ["12.0"]},
              "Own PETG": {"filament_id": "QFJ00", "type": "PETG", "filament_dev_chamber_drying_bed_temperature": [80], "filament_dev_chamber_drying_time": [" 8.5 "]},
              "Bad": {"filament_id": "QFJ01", "type": "PLA", "filament_dev_chamber_drying_bed_temperature": ["hot"], "filament_dev_chamber_drying_time": []},
              "None": {"filament_id": "QFJ02", "type": "PLA"}
            }"#,
        )
        .unwrap();
        let values: Vec<(Option<f64>, Option<f64>)> = d.iter().map(|f| (f.bed_dry, f.bed_dry_hours)).collect();
        assert_eq!(values, [(Some(70.0), Some(12.0)), (Some(80.0), Some(8.5)), (None, None), (None, None)]);
    }

    #[test]
    fn a_failed_read_keeps_the_library_and_a_missing_copy_clears_it() {
        let dir = std::env::temp_dir().join(format!("vo-screen-library-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("qidi-filaments.json");
        let read = || read_library(&path).0;
        assert_eq!(read(), LibraryRead::Missing);
        std::fs::write(&path, r#"{"QIDI PLA Basic": {"filament_id": "QFA00", "type": "PLA"}}"#).unwrap();
        let LibraryRead::Filaments(list) = read() else { panic!("not read") };
        assert_eq!(list.len(), 1);
        std::fs::write(&path, r#"{"QIDI PLA Basic": {"filament_id": "QFA00", "#).unwrap();
        assert_eq!(read(), LibraryRead::Failed, "cut short");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();

        let mut s = crate::data::state::State::default();
        s.filament_library_read(LibraryRead::Filaments(db()));
        assert!(!s.filament_db_error);
        s.filament_library_read(LibraryRead::Failed);
        assert_eq!(s.filament_db.as_deref(), Some(&db()[..]), "the filaments read before stay");
        assert!(s.filament_db_error);
        s.filament_library_read(LibraryRead::Filaments(db()));
        assert!(!s.filament_db_error);
        s.filament_library_read(LibraryRead::Missing);
        assert!(s.filament_db.is_none() && s.filament_db_error, "no library on the printer");
    }

    #[test]
    fn filaments_beyond_the_extruder_go_last_and_come_back_when_it_reaches_them() {
        let mut s = crate::data::state::State::default();
        let d = parse_database(
            r#"{
              "QIDI PPS-CF": {"filament_id": "QFG05", "type": "PPS-CF", "filament_vendor": "QIDI", "nozzle_temperature": [300, 350]},
              "QIDI PLA Basic": {"filament_id": "QFA00", "type": "PLA", "filament_vendor": "QIDI", "nozzle_temperature": [190, 240]},
              "QIDI PET-CF": {"filament_id": "QFE01", "type": "PET-CF", "filament_vendor": "QIDI", "nozzle_temperature": [280, 320]},
              "Acme PLA": {"filament_id": "QFJ00", "type": "PLA", "filament_vendor": "Acme", "nozzle_temperature": [200, 220]}
            }"#,
        );
        s.printer.set_settings(&serde_json::json!({"extruder": {"max_temp": 315}}));
        s.set_filament_db(d);
        let ids = |s: &crate::data::state::State| -> Vec<String> {
            s.filament_db.as_ref().unwrap().iter().map(|f| f.id.clone()).collect()
        };
        assert_eq!(ids(&s), ["QFA00", "QFJ00", "QFG05", "QFE01"]);
        assert_eq!(s.filament_offered, 2);
        assert_eq!(families(&s.filament_db.as_ref().unwrap()[..s.filament_offered]), ["PLA"]);
        s.printer.set_settings(&serde_json::json!({"extruder": {"max_temp": 320}}));
        s.offer_filaments();
        assert_eq!(s.filament_offered, 3);
        assert_eq!(ids(&s)[2], "QFE01");
        s.set_filament_db(None);
        assert_eq!(s.filament_offered, 0);
        assert!(s.filament_db_error);
    }

    #[test]
    fn choices_from_a_small_database() {
        let d = db();
        assert_eq!(families(&d), vec!["PLA", "PETG", "TPU"]);
        assert_eq!(brands(&d, "PLA"), vec!["Bambu", "QIDI"]);
        assert_eq!(brands(&d, "TPU"), vec!["Generic"]);
        assert_eq!(filaments(&d, "PLA", Some("QIDI")).len(), 2);
        assert_eq!(pick_type(&d, "PETG", Some("Polymaker")).unwrap().id, "QFB12");
        assert_eq!(pick_type(&d, "PETG", Some("Bambu")).unwrap().id, "QFB01");
        assert_eq!(pick_type(&d, "TPU", Some("QIDI")).unwrap().id, "QFD01");
        assert_eq!(pick_brand(&d, "PLA", "Bambu").unwrap().id, "QFA30");
        assert_eq!(short_name(&d[1]), "PLA Matte");
        assert_eq!(product_label(&d[1]), "Matte");
        assert_eq!(product_label(&d[4]), "PLA");
    }

    /// QIDI's database from the Max 4's 01.01.07.02, the copy VO UI's tests read.
    static MAX4_DATABASE: &str = include_str!("../../../../../ui/src/qidi/__tests__/fixtures/filament-0.4.json");

    fn max4() -> Vec<Filament> {
        parse_database(MAX4_DATABASE).unwrap()
    }

    fn by_id<'a>(d: &'a [Filament], id: &str) -> &'a Filament {
        d.iter().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn families_and_types_group_the_whole_database() {
        let d = max4();
        assert_eq!(d.len(), 202);
        assert_eq!(families(&d), FAMILY_ORDER.to_vec());
        let labels = |family: &str| -> Vec<String> {
            types(&d, family).iter().map(|t| type_label(&d, t, Language::English)).collect()
        };
        assert_eq!(types(&d, "PLA"), vec!["PLA", "PLA-CF", "PLA-AERO", "PLA-S"]);
        assert_eq!(labels("PLA"), vec!["PLA", "PLA-CF", "PLA Aero", "Support"]);
        assert_eq!(
            types(&d, "PA"),
            vec![
                "PA",
                "PAHT-CF",
                "PA6-CF",
                "PA-CF",
                "PA12-CF",
                "PA6-GF",
                "PAHT",
                "PAHT-GF",
                "UltraPA",
                "UltraPA-CF25",
                "PA-S",
                "PAHT-S"
            ]
        );
        assert_eq!(labels("PA")[10..], ["Support", "PAHT Support"]);
        assert_eq!(labels("ABS"), vec!["ABS", "ABS-GF", "Support"]);
        assert_eq!(labels("PVA"), vec!["PVA"]);
        assert_eq!(type_label(&d, "PLA-S", Language::Russian), "Поддержка");
        assert_eq!(type_label(&d, "PAHT-S", Language::Russian), "Поддержка PAHT");
        assert_eq!(type_label(&d, "PAHT-S", Language::Chinese), "PAHT 支撑");
        // Every type lands in one of the families, and none is left out.
        let grouped: usize = families(&d).iter().map(|f| types(&d, f).len()).sum();
        let mut all: Vec<&str> = d.iter().map(|f| f.kind.as_str()).collect();
        all.sort();
        all.dedup();
        assert_eq!(grouped, all.len());
        assert_eq!(family_of("PC-ABS-FR"), "PC");
        assert_eq!(family_of("UltraPA-CF25"), "PA");
        assert_eq!(family_of("PPA-CF"), "PPA");
        assert_eq!(family_of("PET-CF"), "PET");
    }

    #[test]
    fn brands_put_generic_first_then_a_to_z() {
        let d = max4();
        assert_eq!(
            brands(&d, "PLA"),
            vec!["Generic", "Anycubic", "Bambu", "Creality", "Elegoo", "HATCHBOX", "Overture", "Polymaker", "QIDI"]
        );
        assert_eq!(brands(&d, "PLA-CF"), vec!["Anycubic", "Bambu", "Creality", "Elegoo", "QIDI"]);
    }

    #[test]
    fn filaments_are_named_by_what_sets_them_apart() {
        let d = max4();
        let qidi: Vec<&str> = filaments(&d, "PLA", Some("QIDI")).into_iter().map(product_label).collect();
        assert_eq!(qidi, vec!["Basic", "Matte Basic", "Rapido", "Matte Rapido", "Metal Rapido", "Silk", "Wood Rapido"]);
        assert_eq!(product_label(by_id(&d, "QFL30")), "PLA");
        assert_eq!(product_label(by_id(&d, "QFW05")), "CR-PLA Fluo");
        assert_eq!(product_label(by_id(&d, "QFA92")), "Silk");
        assert_eq!(filaments(&d, "PLA", Some("Bambu")).len(), 18);
    }

    #[test]
    fn a_type_keeps_the_brand_else_generic_else_qidi_else_the_first() {
        let d = max4();
        assert_eq!(pick_type(&d, "PETG", Some("Bambu")).unwrap().id, "QFL31");
        assert_eq!(pick_type(&d, "PETG", Some("Overture")).unwrap().vendor, "Generic");
        assert_eq!(pick_type(&d, "PLA-CF", Some("Overture")).unwrap().vendor, "QIDI");
        assert_eq!(pick_type(&d, "PPA-CF", Some("QIDI")).unwrap().id, "QFZ35");
        assert_eq!(pick_family(&d, "PLA", Some("Polymaker")).unwrap().id, "QFL20");
        assert_eq!(pick_family(&d, "PVA", Some("Bambu")).unwrap().id, "QFZ37");
    }

    fn slot() -> Slot {
        Slot {
            index: 1,
            label: "1B".into(),
            present: true,
            name: None,
            kind: None,
            vendor: None,
            color: Some(Color::hex(0xf2f2f2)),
            filament_id: Some("QFA01".into()),
            min_temp: None,
            max_temp: None,
            box_max_temp: None,
            reading: false,
        }
    }

    #[test]
    fn save_writes_what_vo_ui_writes() {
        let s = slot();
        let picked = Picked { filament: Some("QFA02".into()), color: Some(Color::hex(0xe5484d)) };
        assert_eq!(
            save_script(&s, &picked).unwrap(),
            "SAVE_VARIABLE VARIABLE=filament_slot1 VALUE='\"QFA02\"'\nSAVE_VARIABLE VARIABLE=color_slot1 VALUE=\"['E5484D']\""
        );
        let same = Picked { filament: Some("QFA01".into()), color: s.color };
        assert_eq!(save_script(&s, &same), None);
        assert_eq!(save_script(&s, &Picked::default()), None);
        // A slot saved with an earlier firmware's numeric ID takes the QF ID picked.
        let mut old = slot();
        old.filament_id = Some("2".into());
        let picked = Picked { filament: Some("QFA02".into()), color: old.color };
        assert_eq!(save_script(&old, &picked).unwrap(), "SAVE_VARIABLE VARIABLE=filament_slot1 VALUE='\"QFA02\"'");
    }

    #[test]
    fn a_spool_gives_the_slot_its_material_from_the_library() {
        let d = db();
        let s = slot();
        let spool = |material: Option<&str>, vendor: Option<&str>, name: Option<&str>| Spool {
            material: material.map(String::from),
            vendor: vendor.map(String::from),
            filament: name.map(String::from),
            color: Some(Color::hex(0x1e88e5)),
            ..Spool::default()
        };
        let id = |sp: Spool| spool_filament(&d, &s, &sp).and_then(|p| p.filament);
        // The vendor's filament of that name, whatever the case.
        assert_eq!(id(spool(Some("petg"), Some("polymaker"), Some("PETG"))).as_deref(), Some("QFB12"));
        assert_eq!(id(spool(Some("PLA"), Some("QIDI"), Some("pla matte"))).as_deref(), Some("QFA02"));
        // The slot's own filament stays when it's that material from that vendor, or the spool names no vendor.
        assert_eq!(id(spool(Some("PLA"), Some("QIDI"), Some("Galaxy"))).as_deref(), Some("QFA01"));
        assert_eq!(id(spool(Some("PLA"), None, None)).as_deref(), Some("QFA01"));
        // Else the vendor's first of the material, else the material's as a type choice lands on it.
        assert_eq!(id(spool(Some("PLA"), Some("Bambu"), None)).as_deref(), Some("QFA30"));
        assert_eq!(id(spool(Some("PETG"), Some("Overture"), None)).as_deref(), Some("QFB01"));
        // A material the library doesn't have, or none, leaves the slot as it is.
        assert_eq!(spool_filament(&d, &s, &spool(Some("PLA+"), Some("QIDI"), None)), None);
        assert_eq!(spool_filament(&d, &s, &spool(None, Some("QIDI"), None)), None);
        let picked = spool_filament(&d, &s, &spool(Some("PETG"), Some("Polymaker"), None)).unwrap();
        assert_eq!(
            save_script(&s, &picked).unwrap(),
            "SAVE_VARIABLE VARIABLE=filament_slot1 VALUE='\"QFB12\"'\nSAVE_VARIABLE VARIABLE=color_slot1 VALUE=\"['1E88E5']\""
        );
    }

    /// The `(hex, key)` pairs of VO UI's palette, in order.
    fn vo_ui_palette() -> Vec<(u32, String)> {
        let source = include_str!("../../../../../ui/src/components/box/filament-palette.ts");
        source
            .lines()
            .filter_map(|line| {
                let hex = line.split("hex: '#").nth(1)?.get(..6)?;
                let key = line.split("key: '").nth(1)?.split('\'').next()?;
                Some((u32::from_str_radix(hex, 16).ok()?, key.to_string()))
            })
            .collect()
    }

    fn color_names(locale: &str) -> serde_json::Value {
        let text = match locale {
            "en" => include_str!("../../../../../ui/src/i18n/locales/en/box.json"),
            _ => include_str!("../../../../../ui/src/i18n/locales/ru/box.json"),
        };
        serde_json::from_str::<serde_json::Value>(text).unwrap()["colors"].clone()
    }

    #[test]
    fn palette_and_names_are_vo_uis() {
        let ui = vo_ui_palette();
        assert_eq!(ui.len(), 36);
        let hexes: Vec<u32> = PALETTE.iter().map(|(c, _)| *c).collect();
        assert_eq!(hexes, ui.iter().map(|(c, _)| *c).collect::<Vec<_>>());
        let (en, ru) = (color_names("en"), color_names("ru"));
        for ((_, name), (_, key)) in PALETTE.iter().zip(&ui) {
            assert_eq!(en[key].as_str(), Some(*name), "{key}");
            assert_eq!(ru[key].as_str(), Some(i18n::text(Language::Russian, name)), "{key}");
        }
        assert_eq!(color_name(Color::hex(0x33373D)), Some("Charcoal"));
        // The earlier palette's off-white is custom now.
        assert_eq!(color_name(Color::hex(0xF2EFE8)), None);
    }
}
