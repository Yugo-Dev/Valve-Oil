//! Settings → Screen (mockups `SettingsScreen` and `settings-screen-saver`): the VO screen's brightness, language,
//! sleep, and screensaver, and the printer's icon, name, and accent. Brightness, sleep, and the screensaver are VO UI's
//! Settings → Touchscreen values, and the name and accent are VO UI's Settings → General ones. The icon is set in VO UI
//! only.

use super::{row, Act, Local};
use crate::data::i18n::Language;
use crate::data::state::State;
use crate::data::system::{BRIGHTNESS_MIN, SLEEP_CHOICES};
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::screens::frame::{CONTENT, RAIL};
use crate::screens::scroll;
use crate::screens::{Action, Look};
use crate::ui::frame::Ui;
use crate::ui::slider;
use crate::ui::step::Step;
use crate::ui::widgets::{self, ButtonKind, Label, CONTROL};

/// VO UI's suggested accents (`lib/identity.ts` `PALETTE`), in its order.
pub const PALETTE: [u32; 8] = [0xf0b158, 0xc94558, 0x30a6a6, 0x3f82cf, 0x8b5ec9, 0x3ea35f, 0xd161a2, 0x6f819b];
/// The check on the chosen swatch, as the mockup's `#1b1407`.
const CHECK: Color = Color::hex(0x1b1407);

/// The brightness slider's fraction for a percent from 50 to 100.
pub fn fraction(brightness: f64) -> f32 {
    ((brightness - BRIGHTNESS_MIN) / (100.0 - BRIGHTNESS_MIN)).clamp(0.0, 1.0) as f32
}

/// The percent a slider fraction picks, in VO UI's steps of 5.
pub fn brightness_at(fraction: f32) -> f64 {
    let v = BRIGHTNESS_MIN + fraction.clamp(0.0, 1.0) as f64 * (100.0 - BRIGHTNESS_MIN);
    ((v / 5.0).round() * 5.0).clamp(BRIGHTNESS_MIN, 100.0)
}

/// The part of Settings → Screen that scrolls.
pub fn viewport() -> Rect {
    CONTENT
}

/// The rows' height: Brightness, Language, both Sleep rows, and Screensaver in one card, then 10 px and the printer's
/// two rows in another.
const CONTENT_HEIGHT: f32 = 52.0 * 4.0 + 54.0 + 10.0 + 56.0 * 2.0;

/// How far Settings → Screen overflows its viewport, which it fits in on the panel's 800x480.
pub fn max_scroll() -> f32 {
    scroll::overflow(CONTENT_HEIGHT, viewport().h)
}

/// Draw Settings → Screen clipped to its viewport, so off-screen controls cannot be tapped.
pub fn draw(ui: &mut Ui<Action>, s: &State, look: &Look, local: &Local) {
    let scroll = local.pane_scroll.clamp(0.0, max_scroll());
    let hits = ui.hit_count();
    draw_rows(ui, s, look, scroll);
    scroll::clip(ui, viewport(), hits, RAIL);
}

fn draw_rows(ui: &mut Ui<Action>, s: &State, look: &Look, scroll: f32) {
    let c = Rect::new(CONTENT.x, CONTENT.y - scroll, CONTENT.w, CONTENT.h);
    let top = Rect::new(c.x, c.y, c.w, 52.0 * 4.0 + 54.0);
    widgets::card(ui, top);

    // Brightness: 170 wide, 44 tall, from 50 to 100 percent.
    let r = row(ui, Rect::new(top.x, top.y, top.w, 52.0), "Brightness", None, true);
    let track = Rect::new(r.right() - 170.0, r.center_y() - 22.0, 170.0, 44.0);
    let target = slider::target(track);
    slider::slider(ui, track, fraction(s.system.prefs.brightness), target, Action::Settings(Act::Brightness), true);

    // Language has its own full-width row, matching every other Screen setting.
    let r = row(ui, Rect::new(top.x, top.y + 52.0, top.w, 52.0), "Language", None, false);
    // In VO UI's order, each in its own name.
    let languages = [Language::English, Language::Hungarian, Language::Russian, Language::Chinese, Language::Japanese];
    let labels: Vec<&str> = languages.iter().map(|language| language.name()).collect();
    let style = TextStyle::new(16.0, CONTROL);
    let widths: Vec<f32> = labels.iter().map(|label| 32.0 + ui.measure(label, &style)).collect();
    let mut x = r.right() - widths.iter().sum::<f32>() - 6.0 * (widths.len() - 1) as f32;
    for ((language, label), width) in languages.into_iter().zip(labels).zip(widths) {
        let b = Rect::new(x, r.center_y() - 22.0, width, 44.0);
        let kind = if s.system.prefs.language == language { ButtonKind::On } else { ButtonKind::Plain };
        widgets::button(ui, b, kind, Label::new(label, 16.0), Action::Settings(Act::Language(language)), true);
        x += width + 6.0;
    }

    // Sleep when idle: Never, 5 m, 10 m, 30 m.
    let r = row(ui, Rect::new(top.x, top.y + 104.0, top.w, 52.0), "Sleep when idle", None, false);
    let labels: Vec<String> = SLEEP_CHOICES
        .iter()
        .map(|m| match (s.language(), *m) {
            (_, 0) => ui.tr("Never").to_string(),
            (Language::Hungarian, _) => format!("{m} p"),
            (Language::English, _) => format!("{m} m"),
            (Language::Russian, _) => format!("{m} мин"),
            (Language::Chinese, _) => format!("{m} 分钟"),
            (Language::Japanese, _) => format!("{m} 分"),
        })
        .collect();
    let widths: Vec<f32> = labels.iter().map(|l| 32.0 + ui.measure(l, &TextStyle::new(16.0, CONTROL))).collect();
    let mut x = r.right() - widths.iter().sum::<f32>() - 6.0 * (widths.len() - 1) as f32;
    for ((minutes, label), w) in SLEEP_CHOICES.iter().zip(&labels).zip(&widths) {
        let on = s.system.prefs.sleep_minutes == *minutes;
        let kind = if on { ButtonKind::On } else { ButtonKind::Plain };
        let b = Rect::new(x, r.center_y() - 22.0, *w, 44.0);
        widgets::button(ui, b, kind, Label::new(label, 16.0), Action::Settings(Act::Sleep(*minutes)), true);
        x += w + 6.0;
    }

    // Sleep during prints: lets the screen enter standby while printing.
    let r = row(ui, Rect::new(top.x, top.y + 156.0, top.w, 52.0), "Sleep during prints", None, false);
    let on = s.system.prefs.sleep_during_print;
    let b = Rect::new(r.right() - 88.0, r.center_y() - 20.0, 88.0, 40.0);
    widgets::button(
        ui,
        b,
        if on { ButtonKind::On } else { ButtonKind::Plain },
        Label::new(ui.tr(if on { "On" } else { "Off" }), 15.0),
        Action::Settings(Act::SleepDuringPrint(!on)),
        true,
    );

    // Screensaver: the chosen one drawn small; the page of them opens from it.
    let r = row(ui, Rect::new(top.x, top.y + 208.0, top.w, 54.0), "Screensaver", None, false);
    super::saver::row_button(ui, s, r.right(), r.center_y());

    // The printer: its icon (set in VO UI) beside its name, and its accent.
    let bottom = Rect::new(c.x, top.bottom() + 10.0, c.w, 56.0 + 56.0);
    widgets::card(ui, bottom);
    let r = row(ui, Rect::new(bottom.x, bottom.y, bottom.w, 56.0), "Printer name", None, true);
    let name = s.identity.title();
    let style = TextStyle::new(16.0, CONTROL);
    let w = (16.0 + ui.measure(name, &style).min(300.0) + 12.0 + 17.0 + 16.0).max(200.0);
    let b = Rect::new(r.right() - w, r.center_y() - 24.0, w, 48.0);
    name_button(ui, b, name);
    let tile = Rect::new(b.x - 8.0 - 48.0, r.center_y() - 24.0, 48.0, 48.0);
    let inset = ui.theme.inset;
    ui.push(Step::Box { r: tile, radius: 12.0, fill: inset, ring: None });
    if let Some(mark) = &look.mark {
        let (w, h) = (mark.width as f32, mark.height as f32);
        let (x, y) = ((tile.center_x() - w / 2.0).round(), (tile.center_y() - h / 2.0).round());
        let clip = Rect::new(x, y, w, h);
        ui.push(Step::Image { image: mark.clone(), x: x as i32, y: y as i32, clip, radii: [0.0; 4], opacity: 1.0 });
    }

    let r = row(ui, Rect::new(bottom.x, bottom.y + 56.0, bottom.w, 56.0), "Accent color", None, false);
    let mut x = r.right() - (8.0 * 44.0 + 7.0 * 6.0);
    let accent = s.identity.accent;
    for (i, hex) in PALETTE.iter().enumerate() {
        let color = Color::hex(*hex);
        let sw = Rect::new(x, r.center_y() - 22.0, 44.0, 44.0);
        let t = ui.theme;
        if accent == Some(color) {
            // `0 0 0 2px surface, 0 0 0 4px ink`.
            ui.push(Step::Box { r: sw.inset(-4.0), radius: 16.0, fill: t.ink, ring: None });
            ui.push(Step::Box { r: sw.inset(-2.0), radius: 14.0, fill: t.surface, ring: None });
        }
        ui.push(Step::Box { r: sw, radius: 12.0, fill: color, ring: None });
        if accent == Some(color) {
            ui.push(Step::Icon { icon: Icon::Check, x: sw.x + 12.0, y: sw.y + 12.0, size: 20.0, color: CHECK });
        }
        ui.hit(sw.inset(-3.0), Action::Settings(Act::Accent(i)));
        x += 50.0;
    }
}

/// The name as a `.btn` with the pencil at its right (`justify-between`).
fn name_button(ui: &mut Ui<Action>, b: Rect, name: &str) {
    let action = Action::Settings(Act::EditName);
    let t = ui.theme;
    let fill = if ui.is_pressed(&action) { t.hover_2 } else { t.inset };
    let (line_strong, ink, ink_3) = (t.line_strong, t.ink, t.ink_3);
    ui.push(Step::Box { r: b, radius: 10.0, fill, ring: Some(crate::ui::step::Ring::outset(line_strong, 1.0)) });
    let style = TextStyle::new(16.0, CONTROL);
    let lh = widgets::lh(16.0);
    widgets::text_fit(ui, b.x + 16.0, b.center_y() - lh / 2.0, lh, name, style, ink, b.w - 16.0 - 12.0 - 17.0 - 16.0);
    ui.push(Step::Icon {
        icon: Icon::Pencil,
        x: b.right() - 16.0 - 17.0,
        y: b.center_y() - 8.5,
        size: 17.0,
        color: ink_3,
    });
    ui.hit(b, action);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(language: Language, scroll: f32) -> crate::ui::frame::Frame<Action> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/settings-screen.json");
        let (mut s, _) = crate::fixture::load(&path).unwrap();
        s.system.prefs.language = language;
        let look = Look::new(&s.identity);
        let fonts = crate::gfx::text::Fonts::new();
        let mut ui = Ui::new(&fonts, &look.theme, None).language(language);
        draw(&mut ui, &s, &look, &Local { pane_scroll: scroll, ..Local::default() });
        ui.finish()
    }

    #[test]
    fn brightness_steps() {
        assert_eq!(brightness_at(0.0), 50.0);
        assert_eq!(brightness_at(1.0), 100.0);
        assert_eq!(brightness_at(0.7), 85.0);
        assert_eq!(fraction(85.0), 0.7);
        assert_eq!(fraction(10.0), 0.0);
    }

    #[test]
    fn the_language_buttons_leave_the_brightness_slider_free() {
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let frame = frame(language, 0.0);
            let (track, _) = frame.hits.iter().find(|(_, a)| *a == Action::Settings(Act::Brightness)).unwrap();
            let mut x = track.x;
            while x < track.right() {
                assert_eq!(
                    frame.hit_at(x, track.center_y()),
                    Some(Action::Settings(Act::Brightness)),
                    "{language:?} at x {x}"
                );
                x += 4.0;
            }
            for language in
                [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
            {
                assert!(frame.hits.iter().any(|(_, a)| *a == Action::Settings(Act::Language(language))));
            }
        }
    }

    #[test]
    fn language_is_a_full_row_below_brightness() {
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let frame = frame(language, 0.0);
            let brightness = frame.hits.iter().find(|(_, a)| *a == Action::Settings(Act::Brightness)).unwrap().0;
            for language in
                [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
            {
                let button =
                    frame.hits.iter().find(|(_, a)| *a == Action::Settings(Act::Language(language))).unwrap().0;
                assert!(button.y >= brightness.bottom(), "{language:?} overlaps the brightness row");
            }
        }
    }

    #[test]
    fn every_control_shows_inside_the_content_without_scrolling() {
        assert_eq!(max_scroll(), 0.0);
        let mut expected = vec![
            Action::Settings(Act::Brightness),
            Action::Settings(Act::Language(Language::English)),
            Action::Settings(Act::Language(Language::Russian)),
            Action::Settings(Act::Language(Language::Hungarian)),
            Action::Settings(Act::Language(Language::Chinese)),
            Action::Settings(Act::Language(Language::Japanese)),
            Action::Settings(Act::Sleep(0)),
            Action::Settings(Act::Sleep(5)),
            Action::Settings(Act::Sleep(10)),
            Action::Settings(Act::Sleep(30)),
            Action::Settings(Act::SleepDuringPrint(true)),
            Action::Settings(Act::SaverPicker(true)),
            Action::Settings(Act::EditName),
        ];
        expected.extend((0..PALETTE.len()).map(|accent| Action::Settings(Act::Accent(accent))));
        for language in
            [Language::English, Language::Russian, Language::Hungarian, Language::Chinese, Language::Japanese]
        {
            let top = frame(language, 0.0);
            for action in &expected {
                assert!(top.hits.iter().any(|(_, a)| a == action), "{language:?}: {action:?} is missing");
            }
            assert!(top.hits.iter().all(|(r, _)| {
                r.x >= viewport().x
                    && r.right() <= viewport().right()
                    && r.y >= viewport().y
                    && r.bottom() <= viewport().bottom()
            }));
            // A drag as far as it goes leaves the rows where they are.
            assert_eq!(top.hits, frame(language, f32::MAX).hits, "{language:?}");
        }
    }
}
