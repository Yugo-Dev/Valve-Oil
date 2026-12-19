//! Settings → About: the printer's time zone and clock (`time_zone`), then the versions VO UI's Settings → About lists that the
//! printer reports, Valve Oil's release (with its dev build) and the QIDI firmware from the status service, and
//! Klipper's, Moonraker's, and the host name from Moonraker.

use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::text::TextStyle;
use crate::screens::frame::CONTENT;
use crate::screens::Action;
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, SEMIBOLD};

const ROW: f32 = 52.0;

/// The rows: (name, value or None when unknown, a note under the value).
pub fn rows(s: &State) -> Vec<(&'static str, Option<String>, Option<String>)> {
    let u = &s.system.updates;
    let st = u.status.as_ref();
    let v = &s.system.versions;
    let dev = st.and_then(|st| st.dev_build()).map(|d| match (s.language(), d.is_empty()) {
        (crate::data::i18n::Language::Hungarian, true) => "Fejlesztői verzió".to_string(),
        (crate::data::i18n::Language::English, true) => "Dev build".to_string(),
        (crate::data::i18n::Language::Hungarian, false) => format!("Fejlesztői verzió {d}"),
        (crate::data::i18n::Language::English, false) => format!("Dev build {d}"),
        (crate::data::i18n::Language::Russian, true) => "Версия для разработки".to_string(),
        (crate::data::i18n::Language::Russian, false) => format!("Версия для разработки {d}"),
        (crate::data::i18n::Language::Chinese, true) => "开发版".to_string(),
        (crate::data::i18n::Language::Japanese, true) => "開発ビルド".to_string(),
        (crate::data::i18n::Language::Chinese, false) => format!("开发版 {d}"),
        (crate::data::i18n::Language::Japanese, false) => format!("開発ビルド {d}"),
    });
    vec![
        ("Valve Oil", st.and_then(|st| st.release.clone()), dev),
        ("QIDI firmware", st.and_then(|st| st.firmware.clone()), None),
        ("Klipper", v.klipper.clone(), None),
        ("Moonraker", v.moonraker.clone(), None),
        ("Host name", v.hostname.clone(), None),
    ]
}

pub fn draw(ui: &mut Ui<Action>, s: &State) {
    let c = CONTENT;
    let t = ui.theme;
    let (line, ink, ink_2, ink_3) = (t.line, t.ink, t.ink_2, t.ink_3);
    let rows = rows(s);
    // The time zone and the clock share a card.
    let (zone_h, clock_h) = (super::time_zone::ROW_CARD, super::time_zone::CLOCK_ROW);
    let first = Rect::new(c.x, c.y, c.w, zone_h + 1.0 + clock_h);
    widgets::card(ui, first);
    super::time_zone::row(ui, s, Rect::new(c.x, c.y, c.w, zone_h));
    ui.push(Step::Box { r: Rect::new(c.x, c.y + zone_h, c.w, 1.0), radius: 0.0, fill: line, ring: None });
    super::time_zone::clock_row(ui, s, Rect::new(c.x, c.y + zone_h + 1.0, c.w, clock_h));
    let top = first.bottom() + 12.0;
    let r = Rect::new(c.x, top, c.w, rows.len() as f32 * ROW);
    widgets::card(ui, r);
    // Before the status service has answered, Valve Oil's own versions are still coming.
    let waiting = s.system.updates.status.is_none() && !s.system.updates.unavailable;
    for (i, (name, value, note)) in rows.iter().enumerate() {
        let row = Rect::new(r.x, r.y + i as f32 * ROW, r.w, ROW);
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: line, ring: None });
        }
        let inner = row.inset_xy(16.0, 0.0);
        let style = TextStyle::new(15.0, 400);
        widgets::text(ui, inner.x, inner.center_y() - lh(15.0) / 2.0, lh(15.0), ui.tr(name), style, ink_2);
        let (text, color, weight) = match value {
            Some(v) => (v.clone(), ink, SEMIBOLD),
            None if waiting && i < 2 => ("…".to_string(), ink_3, 400),
            None => (ui.tr("Unknown").to_string(), ink_3, 400),
        };
        let h = lh(15.0) + note.as_ref().map_or(0.0, |_| lh(12.0));
        let top = inner.center_y() - h / 2.0;
        widgets::text_right(ui, inner.right(), top, lh(15.0), &text, TextStyle::new(15.0, weight), color);
        if let Some(n) = note {
            widgets::text_right(ui, inner.right(), top + lh(15.0), lh(12.0), n, TextStyle::new(12.0, 400), ink_3);
        }
    }
}
