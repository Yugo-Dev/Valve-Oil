//! Settings → About's Time zone (mockups `SettingsAboutTimeZone`, `TimeZonePage`, and `TimeZonePageNested`, approved
//! 2026-12-07): the row with the printer's zone and its time, and the page it opens, with the regions on the left and
//! the chosen region's places with each one's time on the right. Tapping a place sets the printer's zone through the
//! status service, as VO UI's Settings → General does.

use super::{Act, TimeZonePage};
use crate::data::state::State;
use crate::data::time_zone::{self, TimeZone};
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::CONTENT;
use crate::screens::{scroll, Action};
use crate::ui::frame::Ui;
use crate::ui::segments::{self, Segment};
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, SEMIBOLD};

/// The Time zone row on About.
pub const ROW_CARD: f32 = 64.0;
/// The Clock row under it, in the same card.
pub const CLOCK_ROW: f32 = 60.0;
/// A place's row in the list.
pub const ROW: f32 = 52.0;
const REGIONS_W: f32 = 250.0;
const REGION_H: f32 = 64.0;
const GAP: f32 = 12.0;
const REGION_GAP: f32 = 8.0;

/// The rows the list shows above the chosen place when the page opens on its region.
const ABOVE_CHOSEN: usize = 3;

/// The Time zone row at the top of About's first card, in `r`: the zone and its time on a button that opens the page.
pub fn row(ui: &mut Ui<Action>, s: &State, r: Rect) {
    let t = ui.theme;
    let (ink, ink_3) = (t.ink, t.ink_3);
    let inner = r.inset_xy(16.0, 0.0);
    widgets::text(
        ui,
        inner.x,
        inner.center_y() - lh(16.0) / 2.0,
        lh(16.0),
        ui.tr("Time zone"),
        TextStyle::new(16.0, SEMIBOLD),
        ink,
    );
    let tz = &s.system.time_zone;
    let Some(info) = &tz.info else {
        let text = if tz.loaded { ui.tr("Unknown") } else { "…" };
        widgets::text_right(
            ui,
            inner.right(),
            inner.center_y() - lh(16.0) / 2.0,
            lh(16.0),
            text,
            TextStyle::new(16.0, 400),
            ink_3,
        );
        return;
    };
    let name = time_zone::label(&info.zone);
    let clock = tz.clock(&info.zone, s.now, s.twelve_hour, s.language()).unwrap_or_default();
    let style = TextStyle::new(16.0, SEMIBOLD);
    let clock_style = TextStyle::new(16.0, SEMIBOLD);
    let (name_w, clock_w) = (ui.measure(&name, &style), ui.measure(&clock, &clock_style));
    let w = 16.0 + name_w + 12.0 + clock_w + 12.0 + 18.0 + 16.0;
    let b = Rect::new(inner.right() - w, r.center_y() - 24.0, w, 48.0);
    widgets::button(ui, b, ButtonKind::Plain, Label::new(ui.tr(""), 16.0), Action::Settings(Act::TimeZone), true);
    let top = b.center_y() - lh(16.0) / 2.0;
    let mut x = b.x + 16.0;
    x += widgets::text(ui, x, top, lh(16.0), &name, style, ink) + 12.0;
    x += widgets::text(ui, x, top, lh(16.0), &clock, clock_style, ink_3) + 12.0;
    ui.push(Step::Icon { icon: Icon::ChevronRight, x, y: b.center_y() - 9.0, size: 18.0, color: ink_3 });
}

/// The Clock row under the time zone, in `r`: the printer's clock for VO UI, the VO screen, and Fluidd, following the
/// time zone or picked, with the printer's refusal of the last pick under its name.
pub fn clock_row(ui: &mut Ui<Action>, s: &State, r: Rect) {
    let t = ui.theme;
    let (ink, bad) = (t.ink, t.bad);
    let inner = r.inset_xy(16.0, 0.0);
    let tz = &s.system.time_zone;
    let clock = s.system.updates.status.as_ref().and_then(|st| st.clock);
    let pick = tz.clock_setting.clone().or_else(|| {
        clock.map(|c| match (c.follows_zone, c.twelve_hour) {
            (true, _) => "zone".to_string(),
            (false, true) => "12".to_string(),
            (false, false) => "24".to_string(),
        })
    });
    let zone = match clock {
        Some(c) if c.zone_twelve_hour => "From time zone (12-hour)",
        Some(_) => "From time zone (24-hour)",
        None => "From time zone",
    };
    let choices = [("zone", zone), ("12", "12-hour"), ("24", "24-hour")]
        .into_iter()
        .map(|(value, name)| Segment {
            label: Label::new(ui.tr(name), 15.0),
            on: pick.as_deref() == Some(value),
            action: Action::Settings(Act::Clock(value.to_string())),
            enabled: clock.is_some() && tz.clock_setting.is_none(),
        })
        .collect::<Vec<_>>();
    let w = segments::width(ui, &choices, 14.0);
    let x = inner.right() - w;
    segments::segments(ui, x, r.center_y() - 22.0, 44.0, 14.0, choices);
    let name_w = x - 12.0 - inner.x;
    if tz.clock_error.is_empty() {
        let top = inner.center_y() - lh(16.0) / 2.0;
        widgets::text(ui, inner.x, top, lh(16.0), ui.tr("Clock"), TextStyle::new(16.0, SEMIBOLD), ink);
    } else {
        let top = inner.center_y() - (lh(16.0) + lh(12.5)) / 2.0;
        widgets::text(ui, inner.x, top, lh(16.0), ui.tr("Clock"), TextStyle::new(16.0, SEMIBOLD), ink);
        let error = match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Nincs megadva · {}", tz.clock_error),
            crate::data::i18n::Language::English => format!("Not set: {}", tz.clock_error),
            crate::data::i18n::Language::Russian => format!("Не задано: {}", tz.clock_error),
            crate::data::i18n::Language::Chinese => format!("未设置：{}", tz.clock_error),
            crate::data::i18n::Language::Japanese => format!("未設定：{}", tz.clock_error),
        };
        widgets::text_fit(ui, inner.x, top + lh(16.0), lh(12.5), &error, TextStyle::new(12.5, 400), bad, name_w);
    }
}

/// The top bar on the page: back, and its name with the printer's refusal under it.
pub fn title(ui: &mut Ui<Action>, r: Rect, tz: &TimeZone) {
    let t = ui.theme;
    let (ink, bad) = (t.ink, t.bad);
    let back = Rect::new(r.x, r.center_y() - 19.0, 44.0, 38.0);
    widgets::button(
        ui,
        back,
        ButtonKind::Plain,
        Label::new(ui.tr(""), 15.0).icon(Icon::ArrowLeft, 20.0),
        Action::Settings(Act::Back),
        true,
    );
    let x = back.right() + 8.0;
    let w = r.right() - x;
    if tz.error.is_empty() {
        widgets::text_fit(
            ui,
            x,
            r.center_y() - lh(18.0) / 2.0,
            lh(18.0),
            ui.tr("Time zone"),
            TextStyle::new(18.0, BOLD),
            ink,
            w,
        );
    } else {
        let top = r.center_y() - (16.0 * 1.25 + lh(12.5)) / 2.0;
        widgets::text_fit(ui, x, top, 16.0 * 1.25, ui.tr("Time zone"), TextStyle::new(16.0, BOLD), ink, w);
        widgets::text_fit(ui, x, top + 16.0 * 1.25, lh(12.5), &tz.error, TextStyle::new(12.5, 400), bad, w);
    }
}

pub(crate) const LIST: scroll::Rows = scroll::Rows {
    area: Rect::new(CONTENT.x + REGIONS_W + GAP, CONTENT.y, CONTENT.w - REGIONS_W - GAP, CONTENT.h),
    height: ROW,
};

/// The first row shown when the page opens on `region`: a few above the printer's zone when it's there, else the top.
pub fn top_for(s: &State, region: &str) -> usize {
    let Some(info) = &s.system.time_zone.info else { return 0 };
    let places = time_zone::places(&info.zones, region);
    let at = places.iter().position(|p| *p == info.zone).unwrap_or(0);
    at.saturating_sub(ABOVE_CHOSEN).min(LIST.last_top(places.len()))
}

pub fn draw(ui: &mut Ui<Action>, s: &State, page: &TimeZonePage) {
    let c = CONTENT;
    let t = ui.theme.clone();
    let tz = &s.system.time_zone;
    let Some(info) = &tz.info else { return };
    let chosen = tz.setting.as_deref().unwrap_or(&info.zone);

    let regions = time_zone::regions(&info.zones);
    let cell = (REGIONS_W - REGION_GAP) / 2.0;
    for (i, region) in regions.iter().enumerate() {
        let r = Rect::new(
            c.x + (i % 2) as f32 * (cell + REGION_GAP),
            c.y + (i / 2) as f32 * (REGION_H + REGION_GAP),
            cell,
            REGION_H,
        );
        let kind = if *region == page.region { ButtonKind::On } else { ButtonKind::Plain };
        let act = Action::Settings(Act::Region(region.to_string()));
        widgets::button(ui, r, kind, Label::new(region, 16.0), act, tz.setting.is_none());
    }

    let r = LIST.area;
    widgets::card(ui, r);
    let places = time_zone::places(&info.zones, &page.region);
    let shown = LIST.shown();
    let top = page.top.min(LIST.last_top(places.len()));
    for (i, name) in places.iter().skip(top).take(shown).enumerate() {
        let row = Rect::new(r.x, r.y + i as f32 * ROW, r.w, ROW);
        if i > 0 {
            ui.push(Step::Box { r: Rect::new(row.x, row.y, row.w, 1.0), radius: 0.0, fill: t.line, ring: None });
        }
        let on = *name == chosen;
        if on {
            // Inset, so the card's rounded corners stay clear on the first and last rows.
            ui.push(Step::Box { r: row.inset(3.0), radius: 10.0, fill: t.accent_tint, ring: None });
        }
        let inner = row.inset_xy(16.0, 0.0);
        let top_y = inner.center_y() - lh(16.0) / 2.0;
        let check_x = inner.right() - 20.0;
        if on {
            ui.push(Step::Icon {
                icon: Icon::Check,
                x: check_x,
                y: row.center_y() - 10.0,
                size: 20.0,
                color: t.accent_ink,
            });
        }
        let clock = tz.clock(name, s.now, s.twelve_hour, s.language()).unwrap_or_default();
        let clock_style = TextStyle::new(15.0, 400);
        let clock_right = check_x - 12.0;
        let clock_x = widgets::text_right(
            ui,
            clock_right,
            inner.center_y() - lh(15.0) / 2.0,
            lh(15.0),
            &clock,
            clock_style,
            if on { t.accent_ink } else { t.ink_2 },
        );
        let style = TextStyle::new(16.0, if on { BOLD } else { SEMIBOLD });
        widgets::text_fit(
            ui,
            inner.x,
            top_y,
            lh(16.0),
            &time_zone::place(name),
            style,
            if on { t.accent_ink } else { t.ink },
            clock_x - 12.0 - inner.x,
        );
        if tz.setting.is_none() && !on {
            ui.hit(row, Action::Settings(Act::Zone(name.to_string())));
        }
    }
    if top + shown < places.len() {
        widgets::fade_bottom(ui, r, r.y + shown as f32 * ROW);
    }
}
