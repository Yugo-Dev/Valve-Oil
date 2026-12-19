//! The USB spool tag reader for the external spool (`vo_usb_tag_reader`, Valve Oil's Klipper module): the reader
//! plugged in and what its last read did, as VO UI shows them on the external spool.

use super::i18n::{text, Language};
use super::printer::Klippy;
use super::state::State;

/// The object the module reports in.
pub const OBJECT: &str = "vo_usb_tag_reader";

/// What the reader's last read did since Klipper started.
#[derive(Clone, Debug, PartialEq)]
pub enum Last {
    /// Nothing read yet.
    None,
    /// A recognized tag set the external spool's filament.
    Applied(String),
    Unrecognized,
    /// Read while a print ran or was paused, so nothing changed.
    Printing,
    /// The tag left the reader before the read finished.
    Incomplete,
}

/// A reader that's plugged in and open.
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub name: String,
    pub last: Last,
}

/// The reader while Klipper is ready and has one open, else None: without the object, while Klipper isn't ready,
/// and while no reader is plugged in.
pub fn read(s: &State) -> Option<Reader> {
    let p = &s.printer;
    if !s.connected || p.klippy != Klippy::Ready || !p.has(OBJECT) {
        return None;
    }
    let name = p.text(OBJECT, "reader").trim();
    if name.is_empty() {
        return None;
    }
    let last = p.get(OBJECT, "last");
    let last = match last["result"].as_str() {
        Some("applied") => Last::Applied(last["filament"].as_str().unwrap_or_default().to_string()),
        Some("unrecognized") => Last::Unrecognized,
        Some("printing") => Last::Printing,
        Some("incomplete") => Last::Incomplete,
        _ => Last::None,
    };
    Some(Reader { name: name.to_string(), last })
}

impl Reader {
    /// The row's text, as VO UI words it.
    pub fn line(&self, language: Language) -> String {
        match &self.last {
            Last::None => text(language, "Tag reader ready").into(),
            Last::Applied(filament) => match language {
                Language::English => format!("Tag read: {filament}"),
                Language::Russian => format!("Метка считана: {filament}"),
                Language::Hungarian => format!("Címke beolvasva: {filament}"),
                Language::Chinese => format!("已读取标签：{filament}"),
                Language::Japanese => format!("タグを読み取りました：{filament}"),
            },
            Last::Unrecognized => text(language, "Tag not recognized").into(),
            Last::Printing => text(language, "Tag ignored during a print").into(),
            Last::Incomplete => text(language, "Tag moved away too soon").into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn state(status: Value) -> State {
        let mut s = State { connected: true, ..State::default() };
        s.printer.objects = vec!["webhooks".into(), OBJECT.into()];
        s.printer.merge(&json!({"webhooks": {"state": "ready"}}));
        s.printer.merge(&json!({ OBJECT: status }));
        s
    }

    #[test]
    fn no_reader_without_the_object_a_name_or_klipper() {
        let mut s = state(json!({"reader": "ACS ACR1552U (072f:2224)", "last": null}));
        assert!(read(&s).is_some());
        s.printer.objects.retain(|o| o != OBJECT);
        assert_eq!(read(&s), None, "older Klipper");
        for reader in [json!(null), json!(""), json!("  ")] {
            assert_eq!(read(&state(json!({"reader": reader, "last": null}))), None);
        }
        for klippy in ["startup", "shutdown", "error"] {
            let mut s = state(json!({"reader": "ACR1552U", "last": null}));
            s.printer.merge(&json!({"webhooks": {"state": klippy}}));
            assert_eq!(read(&s), None, "{klippy}");
        }
        let mut s = state(json!({"reader": "ACR1552U", "last": null}));
        s.connected = false;
        assert_eq!(read(&s), None, "Moonraker lost");
    }

    #[test]
    fn each_last_read_has_its_line() {
        let cases = [
            (json!(null), "Tag reader ready"),
            (
                json!({"result": "applied", "filament": "QIDI PLA Matte", "colors": ["#FFFFFF"]}),
                "Tag read: QIDI PLA Matte",
            ),
            (json!({"result": "unrecognized"}), "Tag not recognized"),
            (json!({"result": "printing"}), "Tag ignored during a print"),
            (json!({"result": "incomplete"}), "Tag moved away too soon"),
        ];
        for (last, line) in cases {
            let s = state(json!({"reader": "ACS ACR1552U (072f:2224)", "last": last.clone()}));
            let reader = read(&s).unwrap();
            assert_eq!(reader.name, "ACS ACR1552U (072f:2224)");
            assert_eq!(reader.line(Language::English), line, "{last}");
            for language in [Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese] {
                assert_ne!(reader.line(language), line, "{line} has a {} translation", language.id());
            }
        }
    }
}
