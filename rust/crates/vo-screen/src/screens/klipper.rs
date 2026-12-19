//! Klipper stopped (mockup `KlipperStopped`, approved 2026-12-06), in place of every screen but Settings while
//! Klipper isn't ready, as VO UI's `KlippyStrip` sits above every screen but Updates: what Klipper is doing, its own
//! message (the first line, then the rest), and Firmware restart and Restart Klipper with VO UI's calls. While Klipper
//! starts there are no buttons, and during a Valve Oil update neither restart is offered, since one could interrupt a
//! board flash.

use super::frame::CONTENT;
use super::Action;
use crate::data::printer::Klippy;
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::{Ring, Step};
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD};

/// The restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// `printer.firmware_restart`.
    FirmwareRestart,
    /// `printer.restart`.
    Restart,
}

/// Whether Klipper stopped takes the screen: Moonraker answers, and Klipper is known not to be ready.
pub fn shown(s: &State) -> bool {
    s.connected && !matches!(s.printer.klippy, Klippy::Ready | Klippy::Unknown)
}

/// VO UI's `klippyTitle`.
pub fn title(k: Klippy, language: crate::data::i18n::Language) -> &'static str {
    let english = match k {
        Klippy::Startup => "Klipper is starting…",
        Klippy::Shutdown => "Klipper stopped",
        Klippy::Error => "Klipper reported an error",
        _ => "Klipper isn’t running",
    };
    crate::data::i18n::text(language, english)
}

/// Klipper's message as lines, without blank ones (as VO UI splits it).
pub fn lines(message: &str) -> Vec<&str> {
    message.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

pub fn draw(ui: &mut Ui<Action>, s: &State) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, bad, bad_tint, inset) = (t.ink, t.ink_2, t.ink_3, t.bad, t.bad_tint, t.inset);
    let r = CONTENT;
    let klippy = s.printer.klippy;
    ui.push(Step::Box { r, radius: 14.0, fill: t.surface, ring: Some(Ring::outset(t.line, 1.0)) });
    ui.push(Step::Box {
        r,
        radius: 14.0,
        fill: crate::gfx::color::Color::TRANSPARENT,
        ring: Some(Ring::inset(bad, 1.5)),
    });
    let inner = r.inset(20.0);

    // The heading: a 48 px tile with the warning, the title, and what it means.
    let tile = Rect::new(inner.x, inner.y, 48.0, 48.0);
    ui.push(Step::Box { r: tile, radius: 12.0, fill: bad_tint, ring: None });
    ui.push(Step::Icon { icon: Icon::TriangleAlert, x: tile.x + 11.0, y: tile.y + 11.0, size: 26.0, color: bad });
    let head = lh(22.0) + lh(14.0);
    let hx = tile.right() + 12.0;
    let hy = tile.center_y() - head / 2.0;
    let hw = inner.right() - hx;
    widgets::text_fit(ui, hx, hy, lh(22.0), title(klippy, s.language()), TextStyle::new(22.0, BOLD), ink, hw);
    let meaning = ui.tr(match klippy {
        Klippy::Startup => "The printer can be used once Klipper is ready.",
        _ => "The printer won't move or heat until Klipper restarts.",
    });
    widgets::text_fit(ui, hx, hy + lh(22.0), lh(14.0), meaning, TextStyle::new(14.0, 400), ink_2, hw);

    let updating = s.system.updates.running();
    let buttons = klippy != Klippy::Startup && !updating;
    let bottom = if buttons || updating { inner.bottom() - 60.0 - 12.0 } else { inner.bottom() };

    // Klipper's message in a 16 px inset box: the first line, then the rest in ink-3, `leading-snug`.
    let msg = lines(&s.printer.klippy_message);
    if !msg.is_empty() {
        let size = 15.0;
        let line = size * 1.375;
        let style = TextStyle::new(size, 500);
        let box_top = tile.bottom() + 12.0;
        let w = inner.w - 32.0;
        let first = widgets::wrap(ui, msg[0], &style, w, 2);
        let room =
            ((bottom - 12.0 - box_top - 32.0 - first.len() as f32 * line - 4.0) / line).floor().max(0.0) as usize;
        let rest = if msg.len() > 1 && room > 0 {
            widgets::wrap(ui, &msg[1..].join(" "), &TextStyle::new(size, 400), w, room)
        } else {
            Vec::new()
        };
        let gap = if rest.is_empty() { 0.0 } else { 4.0 };
        let h = 32.0 + (first.len() + rest.len()) as f32 * line + gap;
        ui.push(Step::Box { r: Rect::new(inner.x, box_top, inner.w, h), radius: 12.0, fill: inset, ring: None });
        let mut y = box_top + 16.0;
        for l in &first {
            widgets::text(ui, inner.x + 16.0, y, line, l, style, ink);
            y += line;
        }
        y += gap;
        for l in &rest {
            widgets::text(ui, inner.x + 16.0, y, line, l, TextStyle::new(size, 400), ink_3);
            y += line;
        }
    }

    let row = Rect::new(inner.x, inner.bottom() - 60.0, inner.w, 60.0);
    if buttons {
        let (left, right) = row.split_left((row.w - 12.0) / 2.0, 12.0);
        widgets::button(
            ui,
            left,
            ButtonKind::Primary,
            Label::new(ui.tr("Firmware restart"), 17.0).icon(Icon::RefreshCw, 20.0),
            Action::Klipper(Act::FirmwareRestart),
            true,
        );
        widgets::button(
            ui,
            right,
            ButtonKind::Plain,
            Label::new(ui.tr("Restart Klipper"), 17.0),
            Action::Klipper(Act::Restart),
            true,
        );
    } else if updating {
        // What the update is doing, in place of the restarts it would be interrupted by.
        let step = s
            .system
            .updates
            .status
            .as_ref()
            .and_then(|st| st.progress.as_ref())
            .filter(|p| p.state == "running" && p.index > 0)
            .map(|p| {
                let name = crate::data::vo_status::progress_step(&p.steps[p.index - 1], s.language());
                match s.language() {
                    crate::data::i18n::Language::Hungarian => format!("{}/{}. lépés · {name}", p.index, p.steps.len()),
                    crate::data::i18n::Language::English => format!("Step {} of {}: {name}", p.index, p.steps.len()),
                    crate::data::i18n::Language::Russian => format!("Шаг {} из {}: {name}", p.index, p.steps.len()),
                    crate::data::i18n::Language::Chinese => {
                        format!("第 {} 步，共 {} 步：{name}", p.index, p.steps.len())
                    }
                    crate::data::i18n::Language::Japanese => {
                        format!("手順 {} / {}：{name}", p.index, p.steps.len())
                    }
                }
            });
        let text = match step {
            Some(step) => match s.language() {
                crate::data::i18n::Language::Hungarian => format!("A Valve Oil frissül. {step}"),
                crate::data::i18n::Language::English => format!("Valve Oil is updating. {step}"),
                crate::data::i18n::Language::Russian => format!("Valve Oil обновляется. {step}"),
                crate::data::i18n::Language::Chinese => format!("Valve Oil 正在更新。{step}"),
                crate::data::i18n::Language::Japanese => format!("Valve Oil をアップデート中です。{step}"),
            },
            None => ui.tr("Valve Oil is updating.").to_string(),
        };
        let y = row.center_y() - lh(15.0);
        widgets::text_fit(ui, row.x, y, lh(15.0), &text, TextStyle::new(15.0, 600), ink_2, row.w);
        let warn = t.warn;
        widgets::text_fit(
            ui,
            row.x,
            y + lh(15.0),
            lh(15.0),
            ui.tr("Don't turn the printer off until it finishes."),
            TextStyle::new(15.0, 500),
            warn,
            row.w,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::color::Theme;
    use crate::gfx::text::Fonts;
    use serde_json::json;

    fn state(klippy: &str) -> State {
        let mut s = State { connected: true, ..State::default() };
        s.printer.merge(&json!({"webhooks": {"state": klippy, "state_message": "MCU 'mcu' shutdown: Timer too close\nThis often indicates the host computer is overloaded."}}));
        s
    }

    fn targets(s: &State) -> Vec<Action> {
        let fonts = Fonts::new();
        let theme = Theme::dark(None);
        let mut ui = Ui::new(&fonts, &theme, None);
        draw(&mut ui, s);
        ui.finish().hits.into_iter().map(|(_, a)| a).collect()
    }

    #[test]
    fn offers_the_restarts_vo_ui_offers() {
        let s = state("shutdown");
        assert!(shown(&s));
        assert_eq!(targets(&s), vec![Action::Klipper(Act::FirmwareRestart), Action::Klipper(Act::Restart)]);
        assert_eq!(lines(&s.printer.klippy_message).len(), 2);
        assert!(targets(&state("startup")).is_empty(), "nothing to restart while Klipper starts");
        assert!(!shown(&state("ready")));
    }

    #[test]
    fn no_restarts_during_an_update() {
        let mut s = state("error");
        s.system.updates.status = crate::data::vo_status::parse(&json!({"schema": 1, "busy": true}));
        assert!(targets(&s).is_empty());
    }
}
