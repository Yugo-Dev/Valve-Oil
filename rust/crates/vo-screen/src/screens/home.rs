//! Home between prints (mockup `home`): the heaters with what each is doing and their last ten minutes, and Preheat
//! beside them (Cool down while any heater has a target) with Dry under it where the printer dries on the bed; the
//! last print with the slicer's picture and how it ended, or the bed's dry while one runs; the loaded filament with
//! what's left on the spool when Spoolman is on, and Unload and Eject; and the fans, with a Box's heat at the end
//! while one heats. The Box's slots are on the Box tab, not here, so any number of Boxes fits.

use super::control::{self, Sub};
use super::dry;
use super::frame::CONTENT;
use super::preheat;
use super::print_flow::finished::Slip;
use super::qbox::BoxAction;
use super::Action;
use crate::data::bed_dry;
use crate::data::format;
use crate::data::power_loss;
use crate::data::printer::{rate_text, trend, Heater, Klippy, Trend};
use crate::data::qbox::{BoxState, EXTERNAL_SLOT};
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, Tone, BOLD, SEMIBOLD};

const GAP: f32 = 12.0;
/// 12 padding, the 21 name row, 6, the 30.84 reading row, 6, the 28 sparkline, 12.
const HEATER_ROW: f32 = 115.84;
/// The fans strip.
const STRIP_ROW: f32 = 58.0;
/// Preheat's tile beside the heaters.
const HEAT_TILE: f32 = 104.0;

pub fn draw(ui: &mut Ui<Action>, s: &State) {
    let c = CONTENT;
    // Derived once a frame: the loaded card's buttons need the whole model, the rest its Box state.
    let model = crate::data::box_model::derive(s);
    let b = &model.base;
    let (heaters_row, rest) = c.split_top(HEATER_ROW, GAP);
    let fans = crate::data::control::fans(&s.printer);
    let box_heat = b.climates.iter().any(|c| c.target.is_some_and(|t| t > 0.0));
    let middle = if !fans.is_empty() || box_heat {
        let (middle, strip) = rest.split_bottom(STRIP_ROW, GAP);
        fans_strip(ui, strip, s, b, &fans);
        middle
    } else {
        rest
    };
    heaters(ui, heaters_row, s);
    let third = (c.w - 2.0 * GAP) / 3.0;
    let (last, loaded) = middle.split_right(third, GAP);
    last_print(ui, last, s);
    loaded_card(ui, loaded, s, &model);
}

/// The heater tiles, one column each (three on a Max 4: nozzle, bed, chamber), and Preheat, or Cool down while any
/// heater has a target, with Dry under it between prints. While the bed dries, Cool down shows, and ends the dry.
fn heaters(ui: &mut Ui<Action>, r: Rect, s: &State) {
    let list: Vec<Heater> = control::heaters(&s.printer).into_iter().take(4).collect();
    if list.is_empty() {
        return;
    }
    let ready = s.printer.ready();
    let heating = list.iter().any(|h| s.printer.num(&h.object, "target").unwrap_or(0.0) > 0.0);
    let (kind, label, icon, action) = if heating || bed_dry::drying(&s.printer) {
        (ButtonKind::Plain, "Cool down", Icon::Snowflake, Action::Control(control::Act::CoolDown))
    } else {
        (ButtonKind::Primary, "Preheat", Icon::Flame, Action::Preheat(preheat::Act::Open))
    };
    // As wide as its label needs, as Russian's Преднагрев does.
    let style = TextStyle::new(15.0, widgets::CONTROL);
    let w = HEAT_TILE.max((ui.measure(ui.tr(label), &style) + 24.0).ceil());
    let (r, tile) = r.split_right(w, GAP);
    if bed_dry::offered(&s.printer) {
        let (top, bottom) = tile.split_top((tile.h - 8.0) / 2.0, 8.0);
        tile_button(ui, top, kind, label, icon, action, ready, 20.0);
        let dry = Action::Dry(dry::Act::Open);
        tile_button(ui, bottom, ButtonKind::Plain, "Dry", Icon::Droplets, dry, ready, 20.0);
    } else {
        tile_button(ui, tile, kind, label, icon, action, ready, 26.0);
    }
    let n = list.len() as f32;
    let w = (r.w - GAP * (n - 1.0)) / n;
    for (i, h) in list.iter().enumerate() {
        idle_tile(ui, Rect::new(r.x + i as f32 * (w + GAP), r.y, w, r.h), s, h);
    }
}

/// A button beside the heaters with its icon over its label, as the mockup's Preheat tile stacks them.
#[allow(clippy::too_many_arguments)]
fn tile_button(
    ui: &mut Ui<Action>,
    tile: Rect,
    kind: ButtonKind,
    label: &'static str,
    icon: Icon,
    action: Action,
    enabled: bool,
    size: f32,
) {
    widgets::button(ui, tile, kind, Label::new(ui.tr(""), 15.0), action, enabled);
    let ink = match (kind, enabled) {
        (_, false) => ui.theme.ink_3,
        (ButtonKind::Primary, _) => ui.theme.on_accent,
        _ => ui.theme.ink,
    };
    let style = TextStyle::new(15.0, widgets::CONTROL);
    let gap = if size > 22.0 { 6.0 } else { 2.0 };
    let block = size + gap + lh(15.0);
    let top = tile.center_y() - block / 2.0;
    ui.push(Step::Icon { icon, x: tile.center_x() - size / 2.0, y: top, size, color: ink });
    let label = ui.fit(ui.tr(label), &style, tile.w - 12.0);
    let w = ui.measure(&label, &style);
    widgets::text(ui, tile.center_x() - w / 2.0, top + size + gap, lh(15.0), &label, style, ink);
}

/// The mockups' `IdleTile`.
fn idle_tile(ui: &mut Ui<Action>, r: Rect, s: &State, h: &Heater) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, color) = (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.series(h.series));
    widgets::card(ui, r);
    ui.hit(r, Action::Temps);
    let inner = r.inset(12.0);
    let temp = s.printer.num(&h.object, "temperature");
    let target = s.printer.num(&h.object, "target").unwrap_or(0.0);
    // The name row, 18 tall: swatch, name, and the target or Off at the right.
    // The name row is as tall as the 14 px name's line, 21; the swatch is centred in it.
    widgets::swatch(ui, inner.x, inner.y + 1.5, color);
    widgets::text(
        ui,
        inner.x + 12.0,
        inner.y,
        lh(14.0),
        &crate::data::printer::heater_label(&h.object, s.language()),
        TextStyle::new(14.0, SEMIBOLD),
        ink_2,
    );
    let (right, right_color) =
        if target > 0.0 { (format!("→ {target:.0}°"), accent_ink) } else { (ui.tr("Off").to_string(), ink_3) };
    widgets::text_right(
        ui,
        inner.right(),
        inner.y + (21.0 - lh(13.0)) / 2.0,
        lh(13.0),
        &right,
        TextStyle::new(13.0, 400),
        right_color,
    );
    // The reading and what it's doing, on one baseline.
    let base = baseline(inner.y + 27.0, 30.0, 30.0);
    let reading = temp.map_or("—".to_string(), |v| format!("{v:.0}°"));
    let log = s.printer.logs.get(&h.object);
    let trend = log.and_then(|l| trend(&l.temps, target));
    let doing = match trend {
        Some(Trend::Holding) => ui.tr("Holding").to_string(),
        Some(Trend::Eta(secs)) => match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Fűtés · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::English => format!("Heating · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Russian => format!("Нагрев · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Chinese => format!("加热中 · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Japanese => format!("加熱中 · {}", format::duration(secs, s.language())),
        },
        Some(Trend::Rate(r)) if r < 0.0 => format!("{} {}", ui.tr("Cooling"), rate_text(r)),
        Some(Trend::Rate(r)) => format!("{} {}", ui.tr("Warming"), rate_text(r)),
        Some(Trend::Steady) => ui.tr("Steady").to_string(),
        None => String::new(),
    };
    let num = TextStyle::new(30.0, BOLD);
    let small = TextStyle::new(13.0, 400);
    // Beside the narrower tiles next to Preheat, the trend drops its word when it doesn't fit.
    let room = inner.w - ui.measure(&reading, &num) - 8.0;
    let doing = if ui.measure(&doing, &small) <= room {
        doing
    } else {
        match trend {
            Some(Trend::Eta(secs)) => format::duration(secs, s.language()),
            Some(Trend::Rate(r)) => rate_text(r),
            _ => doing,
        }
    };
    widgets::text_runs(ui, inner.x, base, &[(&reading, num, ink, 0.0), (&doing, small, ink_2, 8.0)]);
    if let Some(log) = log {
        widgets::spark(ui, Rect::new(inner.x, inner.bottom() - 28.0, inner.w, 28.0), log, color, None, 10.0);
    }
}

/// The mockups' `ReadyThumb`: the last print with its picture, how it ended, and Print again. An interrupted
/// print that can be resumed takes its place, as on VO UI's Home.
fn last_print(ui: &mut Ui<Action>, r: Rect, s: &State) {
    if let Some(run) = bed_dry::running(&s.printer) {
        return dry_card(ui, r, s, &run);
    }
    if let Some(offer) = power_loss::shown(s) {
        return power_loss_card(ui, r, s, &offer);
    }
    let t = ui.theme;
    let (ink, ink_2, ink_3, inset) = (t.ink, t.ink_2, t.ink_3, t.inset);
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    let (pic, info) = inner.split_left(150.0, 16.0);
    ui.push(Step::Box { r: pic, radius: 12.0, fill: inset, ring: None });
    let job = s.last_job.as_ref();
    if let Some(thumb) = job.and_then(|j| s.thumbs.get(&j.filename)) {
        let img = &thumb.image;
        let (x, y) = (pic.x.round() as i32, (pic.y + 16.0).round() as i32);
        ui.push(Step::Image { image: img.clone(), x, y, clip: pic, radii: [12.0; 4], opacity: 1.0 });
    }
    // The label row is as tall as the pill.
    let (_, pill_h) = widgets::pill_size(ui, ui.tr("Completed"));
    widgets::section_label(ui, info.x, info.y + (pill_h - lh(11.0)) / 2.0, ui.tr("Last print"));
    let button = Rect::new(info.x, info.bottom() - 52.0, info.w, 52.0);
    let Some(job) = job else {
        widgets::text(
            ui,
            info.x,
            info.y + pill_h + 4.0,
            lh(16.0),
            ui.tr("No prints yet"),
            TextStyle::new(16.0, SEMIBOLD),
            ink_2,
        );
        return;
    };
    let (status, tone) = match job.status.as_str() {
        "completed" => ("Completed", Tone::Good),
        "cancelled" if Slip::read(s).is_some_and(|slip| slip.matches(job)) => ("Auto-cancelled", Tone::Bad),
        "cancelled" => ("Cancelled", Tone::Warn),
        "error" | "klippy_shutdown" | "klippy_disconnect" | "server_exit" | "interrupted" => ("Failed", Tone::Bad),
        "in_progress" => ("Printing", Tone::Accent),
        _ => ("Ended", Tone::Muted),
    };
    let status = ui.tr(status);
    let (pw, _) = widgets::pill_size(ui, status);
    widgets::pill(ui, info.right() - pw, info.y, status, tone);
    let mut y = info.y + pill_h + 4.0;
    let title_h = lh(20.0);
    widgets::text_fit(
        ui,
        info.x,
        y,
        title_h,
        &format::display_name(&job.filename),
        TextStyle::new(20.0, BOLD),
        ink,
        info.w,
    );
    y += title_h;
    let mut facts = vec![format::duration(job.print_duration, s.language())];
    let weight = job.meta.filament_weight_total.map(|g| format::weight(g, s.language()));
    let kind = job.meta.filament_type.clone();
    match (weight, kind) {
        (Some(w), Some(k)) => facts.push(format!("{w} {k}")),
        (Some(w), None) => facts.push(w),
        (None, Some(k)) => facts.push(k),
        (None, None) => {}
    }
    if let Some(lh) = job.meta.layer_height {
        facts.push(match s.language() {
            crate::data::i18n::Language::Hungarian => format!("{lh:.2} mm"),
            crate::data::i18n::Language::English => format!("{lh:.2} mm"),
            crate::data::i18n::Language::Russian => format!("{lh:.2} мм"),
            crate::data::i18n::Language::Chinese => format!("{lh:.2} mm"),
            crate::data::i18n::Language::Japanese => format!("{lh:.2} mm"),
        });
    }
    let lh14 = lh(14.0);
    widgets::text_fit(ui, info.x, y, lh14, &facts.join(" · "), TextStyle::new(14.0, 400), ink_2, info.w);
    y += lh14;
    if let Some(end) = job.end_time {
        widgets::text_fit(
            ui,
            info.x,
            y,
            lh14,
            &format::ago(end, s.now, s.language()),
            TextStyle::new(14.0, 400),
            ink_3,
            info.w,
        );
    }
    // Print again only while a print can start, and only for the file printed, still in the G-code folder: QIDI's
    // power-loss copy outside it isn't one to start, and a file deleted or replaced since isn't the one printed.
    // Shown on Moonraker's word that Klipper is ready, and on only once Klipper has answered, so it doesn't come and go
    // after a reconnect.
    let ready = s.printer.klippy == Klippy::Ready && !s.printer.job_active() && !bed_dry::drying(&s.printer);
    if ready && job.exists && !job.filename.starts_with('/') {
        let repeat = Label::new(ui.tr("Print again"), 16.0).icon(Icon::RotateCcw, 18.0);
        let action = Action::PrintAgain(job.filename.clone());
        widgets::button(ui, button, ButtonKind::Primary, repeat, action, s.printer.ready());
    }
}

/// The running dry in the last print's place, as VO UI's print card shows it: Drying filament, its temperature and
/// time left, and Stop, which asks nothing.
fn dry_card(ui: &mut Ui<Action>, r: Rect, s: &State, run: &bed_dry::Running) {
    let t = ui.theme;
    let (ink, accent_ink) = (t.ink, t.accent_ink);
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    let title_h = lh(20.0);
    let icon_y = inner.y + (title_h - 22.0) / 2.0;
    ui.push(Step::Icon { icon: Icon::Droplets, x: inner.x, y: icon_y, size: 22.0, color: accent_ink });
    let title = ui.tr("Drying filament");
    widgets::text_fit(ui, inner.x + 30.0, inner.y, title_h, title, TextStyle::new(20.0, BOLD), ink, inner.w - 30.0);
    let y = inner.y + title_h + 12.0;
    let col = (inner.w - 16.0) / 2.0;
    let temp = run.temperature.map_or("—".to_string(), |v| format!("{v:.0} °C"));
    let left = format::duration(bed_dry::left(run, s.now), s.language());
    for (i, (label, value)) in [(ui.tr("Temperature"), temp), (ui.tr("Time left"), left)].into_iter().enumerate() {
        let x = inner.x + i as f32 * (col + 16.0);
        widgets::section_label(ui, x, y, label);
        let style = TextStyle::new(24.0, BOLD);
        widgets::text_fit(ui, x, y + lh(11.0) + 2.0, lh(24.0), &value, style, ink, col);
    }
    let stop = Rect::new(inner.x, inner.bottom() - 52.0, inner.w, 52.0);
    let label = Label::new(s.language().select("Stop", "Остановить"), 16.0).icon(Icon::Square, 18.0);
    widgets::button(ui, stop, ButtonKind::Plain, label, Action::Dry(dry::Act::Stop), s.printer.ready());
}

/// VO UI's `PowerLossResume`: the interrupted print, the layer it stopped at, and Resume print and Discard, each of
/// which asks first.
fn power_loss_card(ui: &mut Ui<Action>, r: Rect, s: &State, offer: &power_loss::Offer) {
    let t = ui.theme;
    let (ink, ink_2, warn) = (t.ink, t.ink_2, t.warn);
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    let label = ui.tr("Print interrupted").to_uppercase();
    widgets::text(ui, inner.x, inner.y, lh(11.0), &label, widgets::SECTION_LABEL, warn);
    let mut y = inner.y + lh(11.0) + 6.0;
    let title_h = lh(20.0);
    let name = format::display_name(&offer.filename);
    widgets::text_fit(ui, inner.x, y, title_h, &name, TextStyle::new(20.0, BOLD), ink, inner.w);
    y += title_h;
    let stopped = match s.language() {
        crate::data::i18n::Language::Hungarian => format!("Leállt a(z) {}. rétegnél", offer.layer),
        crate::data::i18n::Language::English => format!("Stopped at layer {}", offer.layer),
        crate::data::i18n::Language::Russian => format!("Остановлена на слое {}", offer.layer),
        crate::data::i18n::Language::Chinese => format!("停在第 {} 层", offer.layer),
        crate::data::i18n::Language::Japanese => format!("レイヤー {} で停止", offer.layer),
    };
    widgets::text_fit(ui, inner.x, y, lh(14.0), &stopped, TextStyle::new(14.0, 400), ink_2, inner.w);
    y += lh(14.0);
    // Klipper refuses the resume while the toolhead's switch sees no filament: Resume is off until it's loaded.
    let missing = power_loss::filament_missing(s);
    if missing {
        let load = ui.tr("Load filament first");
        widgets::text_fit(ui, inner.x, y, lh(14.0), load, TextStyle::new(14.0, SEMIBOLD), warn, inner.w);
    }
    let on = !s.power_loss.sending;
    let buttons = Rect::new(inner.x, inner.bottom() - 52.0, inner.w, 52.0);
    // Each label 12 px inside its button; the icons go when both labels don't fit with them, as in Russian.
    let pad = 24.0;
    let (resume, discard) = (ui.tr("Resume print"), ui.tr("Discard"));
    let iconed = (Label::new(resume, 16.0).icon(Icon::Play, 18.0), Label::new(discard, 16.0).icon(Icon::X, 18.0));
    let fits = iconed.0.width(ui) + iconed.1.width(ui) + 2.0 * pad + 8.0 <= buttons.w;
    let (resume, discard) = if fits { iconed } else { (Label::new(resume, 16.0), Label::new(discard, 16.0)) };
    let first =
        ((buttons.w - 8.0) * 1.4 / 2.4).max(resume.width(ui) + pad).min(buttons.w - 8.0 - discard.width(ui) - pad);
    let (left, right) = buttons.split_left(first, 8.0);
    let ask = Action::PowerLoss(PowerLossAct::AskResume);
    widgets::button(ui, left, ButtonKind::Primary, resume, ask, on && !missing);
    widgets::button(ui, right, ButtonKind::Plain, discard, Action::PowerLoss(PowerLossAct::AskDiscard), on);
}

/// The power-loss resume's controls on Home and its two questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerLossAct {
    /// Ask whether to resume.
    AskResume,
    /// Ask whether to discard.
    AskDiscard,
    /// Resume confirmed.
    Resume,
    /// Discard confirmed.
    Discard,
}

/// The mockups' `LoadedGauge`: the filament feeding the toolhead, its spool, what's left on it when Spoolman knows,
/// and Unload.
fn loaded_card(ui: &mut Ui<Action>, r: Rect, s: &State, model: &crate::data::box_model::BoxModel) {
    let b = &model.base;
    let t = ui.theme;
    let (ink, ink_2, ink_3) = (t.ink, t.ink_2, t.ink_3);
    widgets::card(ui, r);
    let inner = r.inset(16.0);
    widgets::section_label(ui, inner.x, inner.y, ui.tr("Loaded"));
    let row_y = inner.y + lh(11.0) + 6.0;
    let slot = b.loaded.and_then(|i| b.slot(i));
    // With Spoolman, the spool, its name, and what's left open the loaded slot's spool page; the link says so.
    let spool_link = slot.filter(|_| s.spoolman).map(|sl| sl.index);
    if spool_link.is_some() {
        let text = match &s.spool {
            Some(sp) => format!("#{}", sp.id),
            None => ui.tr("No spool").to_string(),
        };
        let style = TextStyle::new(13.0, SEMIBOLD);
        let chevron = inner.right() - 16.0;
        widgets::text_right(ui, chevron, inner.y + (lh(11.0) - lh(13.0)) / 2.0, lh(13.0), &text, style, t.accent_ink);
        ui.push(Step::Icon {
            icon: Icon::ChevronRight,
            x: chevron,
            y: inner.y + (lh(11.0) - 16.0) / 2.0,
            size: 16.0,
            color: t.accent_ink,
        });
    }
    let (color, present) = slot.map_or((None, false), |sl| (sl.color, sl.present));
    widgets::spool(ui, inner.x + 27.0, row_y + 27.0, 48.0, color, present, false);
    let text_x = inner.x + 54.0 + 12.0;
    let text_w = inner.right() - text_x;
    let name = match slot {
        Some(sl) => sl.name.clone().or_else(|| sl.kind.clone()).unwrap_or_else(|| ui.tr("Unknown filament").into()),
        None => ui.tr("Nothing loaded").into(),
    };
    let name_style = TextStyle::new(16.0, BOLD);
    let lines = widgets::wrap(ui, &name, &name_style, text_w, 2);
    let sub = slot.map(|sl| {
        let mut parts = Vec::new();
        if sl.index == EXTERNAL_SLOT {
            parts.push(ui.tr("External spool").to_string());
        } else {
            parts.push(format!("Box {}", sl.index / 4 + 1));
            parts.push(sl.label.clone());
        }
        if let Some(tools) = b.tools.get(&sl.index) {
            parts.push(tools.join(", "));
        }
        parts.join(" · ")
    });
    let block_h = lines.len() as f32 * 20.0 + if sub.is_some() { lh(13.0) } else { 0.0 };
    // The mockup's gaps are 8 with 4 more above the gauge; 6 keeps a two-line name and the gauge above Unload.
    let mut y = row_y + (54.0 - block_h).max(0.0) / 2.0;
    for line in &lines {
        widgets::text(ui, text_x, y, 20.0, line, name_style, ink);
        y += 20.0;
    }
    if let Some(sub) = &sub {
        widgets::text_fit(ui, text_x, y, lh(13.0), sub, TextStyle::new(13.0, 400), ink_2, text_w);
    }
    let mut y = row_y + 54.0f32.max(block_h) + 6.0;
    if let Some(i) = spool_link {
        // The spool page opens from the card above the buttons.
        ui.hit(Rect::new(r.x, r.y, r.w, inner.bottom() - 44.0 - 4.0 - r.y), Action::Box(BoxAction::OpenSpool(i)));
        if s.spool.is_none() {
            let row = Rect::new(inner.x, y, inner.w, 32.0);
            ui.push(Step::Box {
                r: row,
                radius: 8.0,
                fill: crate::gfx::color::Color::TRANSPARENT,
                ring: Some(crate::ui::step::Ring::inset(t.line_strong, 1.0)),
            });
            let style = TextStyle::new(14.0, SEMIBOLD);
            let label = ui.tr("Choose spool");
            let w = ui.measure(label, &style);
            widgets::text(ui, row.center_x() - w / 2.0, row.center_y() - lh(14.0) / 2.0, lh(14.0), label, style, ink_2);
            y += 32.0 + 12.0;
        }
    }
    if let (true, Some(spool)) = (s.spoolman && slot.is_some(), s.spool.as_ref()) {
        if let Some(left) = spool.remaining_weight {
            let lh = lh(13.0);
            widgets::text(
                ui,
                inner.x,
                y,
                lh,
                &match s.language() {
                    crate::data::i18n::Language::Hungarian => format!("Még {}", format::weight(left, s.language())),
                    crate::data::i18n::Language::English => format!("{} left", format::weight(left, s.language())),
                    crate::data::i18n::Language::Russian => format!("Осталось {}", format::weight(left, s.language())),
                    crate::data::i18n::Language::Chinese => format!("剩余 {}", format::weight(left, s.language())),
                    crate::data::i18n::Language::Japanese => format!("残り {}", format::weight(left, s.language())),
                },
                TextStyle::new(13.0, BOLD),
                ink,
            );
            if let Some(total) = spool.initial_weight.filter(|w| *w > 0.0) {
                widgets::text_right(
                    ui,
                    inner.right(),
                    y,
                    lh,
                    &match s.language() {
                        crate::data::i18n::Language::Hungarian => format!("/ {}", format::weight(total, s.language())),
                        crate::data::i18n::Language::English => format!("of {}", format::weight(total, s.language())),
                        crate::data::i18n::Language::Russian => format!("из {}", format::weight(total, s.language())),
                        crate::data::i18n::Language::Chinese => format!("共 {}", format::weight(total, s.language())),
                        crate::data::i18n::Language::Japanese => format!("/ {}", format::weight(total, s.language())),
                    },
                    TextStyle::new(13.0, 400),
                    ink_3,
                );
                widgets::bar(ui, Rect::new(inner.x, y + lh + 4.0, inner.w, 8.0), (left / total) as f32);
            }
            y += lh + 12.0;
        }
    }
    let _ = y;
    // Only what fits where the filament is, as the Box tab shows it: Unload and Eject at the toolhead. With nothing
    // loaded, the Box tab, where every slot loads; with no Box, the external spool's Load or Unload.
    let row = Rect::new(inner.x, inner.bottom() - 44.0, inner.w, 44.0);
    let shown_slot = slot.map(|sl| sl.index).or((b.box_count == 0).then_some(EXTERNAL_SLOT));
    let mut buttons: Vec<(&str, Icon, BoxAction, bool)> = Vec::new();
    if let Some(sl) = shown_slot.and_then(|i| model.slot(i)) {
        let shown = crate::data::box_model::shown_buttons(model, sl);
        let a = crate::data::box_model::slot_actions(model, sl);
        if shown.load {
            buttons.push(("Load", Icon::ArrowDownToLine, BoxAction::Load(sl.index), a.load));
        }
        if shown.unload {
            buttons.push(("Unload", Icon::ArrowUpFromLine, BoxAction::Unload(sl.index), a.unload));
        }
        if shown.eject {
            buttons.push(("Eject", Icon::Eject, BoxAction::Eject(sl.index), a.eject));
        }
    }
    if buttons.is_empty() {
        if b.box_count > 0 {
            let label = Label::new(ui.tr("Box"), 15.0).icon(Icon::Box, 17.0);
            widgets::button(ui, row, ButtonKind::Plain, label, Action::Box(BoxAction::Open(None)), true);
        }
        return;
    }
    let n = buttons.len() as f32;
    let compact = s.language() != crate::data::i18n::Language::English && buttons.len() > 1;
    let available = row.w - 8.0 * (n - 1.0);
    let style = TextStyle::new(15.0, widgets::CONTROL);
    let widths: Vec<f32> = buttons
        .iter()
        .map(|(label, _, _, _)| if compact { 0.0 } else { 17.0 + 7.0 } + ui.measure(ui.tr(label), &style))
        .collect();
    let total: f32 = widths.iter().sum();
    let mut x = row.x;
    for ((label, icon, action, on), needed) in buttons.into_iter().zip(widths) {
        let w = available * needed / total;
        let r = Rect::new(x, row.y, w, row.h);
        let label =
            if compact { Label::new(ui.tr(label), 15.0) } else { Label::new(ui.tr(label), 15.0).icon(icon, 17.0) };
        widgets::button(ui, r, ButtonKind::Plain, label, Action::Slot(action), on);
        x = r.right() + 8.0;
    }
}

/// A fan's short name on the strip.
fn fan_label(object: &str) -> &'static str {
    match object {
        "fan_generic auxiliary_cooling_fan" => "Aux",
        "fan_generic chamber_circulation_fan" => "Exhaust",
        _ => "Part",
    }
}

/// The fans at a glance, which open Control's Fans, and a Box's heat at the right while one heats, with its time left
/// on a timed heat, which opens that Box.
fn fans_strip(ui: &mut Ui<Action>, r: Rect, s: &State, b: &BoxState, fans: &[crate::data::control::Fan]) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, line) = (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.line);
    widgets::card(ui, r);
    let inner = r.inset_xy(16.0, 6.0);
    let mid = inner.center_y();
    // The Box heat at the right first, so the fans know where to stop.
    let heating: Vec<_> = b.climates.iter().filter(|c| c.target.is_some_and(|t| t > 0.0)).collect();
    let right;
    if let Some(first) = heating.first() {
        let lh1 = 14.0 * 1.25;
        let lh2 = 13.0 * 1.25;
        let top = mid - (lh1 + lh2) / 2.0;
        let left_of =
            |c: &crate::data::qbox::Climate| crate::data::box_model::heat_left(Some(c), s.now).filter(|l| *l > 0.0);
        let (what, left, second) = if heating.len() == 1 {
            let target = first.target.unwrap_or(0.0);
            let what = match s.language() {
                crate::data::i18n::Language::Hungarian => format!("Fűtés {target:.0}°-ra"),
                crate::data::i18n::Language::English => format!("Heating {target:.0}°"),
                crate::data::i18n::Language::Russian => format!("Нагрев до {target:.0}°"),
                crate::data::i18n::Language::Chinese => format!("加热至 {target:.0}°"),
                crate::data::i18n::Language::Japanese => format!("{target:.0}° に加熱中"),
            };
            let climate = [first.humidity.map(|v| format!("{v:.0}%")), first.temperature.map(|v| format!("{v:.0} °C"))]
                .into_iter()
                .flatten();
            let second =
                std::iter::once(format!("Box {}", first.number)).chain(climate).collect::<Vec<_>>().join(" · ");
            (what, left_of(first), second)
        } else {
            let soonest = heating
                .iter()
                .filter_map(|c| left_of(c))
                .fold(None, |m: Option<f64>, l| Some(m.map_or(l, |m| m.min(l))));
            let names = heating.iter().map(|c| format!("Box {}", c.number)).collect::<Vec<_>>().join(", ");
            let what = match s.language() {
                crate::data::i18n::Language::Hungarian => format!("{} Box fűt", heating.len()),
                crate::data::i18n::Language::English => format!("{} Boxes heating", heating.len()),
                crate::data::i18n::Language::Russian => format!("Box с нагревом: {}", heating.len()),
                crate::data::i18n::Language::Chinese => format!("{} 个 Box 加热中", heating.len()),
                crate::data::i18n::Language::Japanese => format!("{} 台の Box を加熱中", heating.len()),
            };
            (what, soonest, names)
        };
        let left = left.map_or(String::new(), |l| format!(" · {}", format::duration(l, s.language())));
        let runs = [
            (what.as_str(), TextStyle::new(14.0, SEMIBOLD), accent_ink, 0.0),
            (left.as_str(), TextStyle::new(14.0, SEMIBOLD), ink, 0.0),
        ];
        let w1 = widgets::runs_width(ui, &runs);
        let w2 = ui.measure(&second, &TextStyle::new(13.0, 400));
        let w = w1.max(w2);
        let x = inner.right() - w;
        widgets::text_runs(ui, x, baseline(top, lh1, 14.0), &runs);
        widgets::text(ui, x, top + lh1, lh2, &second, TextStyle::new(13.0, 400), ink_2);
        let icon_x = x - 10.0 - 18.0;
        ui.push(Step::Icon { icon: Icon::Flame, x: icon_x, y: mid - 9.0, size: 18.0, color: accent_ink });
        let divider = icon_x - 16.0;
        ui.push(Step::Box { r: Rect::new(divider, r.y + 10.0, 1.0, r.h - 20.0), radius: 0.0, fill: line, ring: None });
        let open = BoxAction::Open(Some((first.number - 1) * 4));
        ui.hit(Rect::new(divider, r.y, r.right() - divider, r.h), Action::Box(open));
        right = divider - 16.0;
    } else {
        ui.push(Step::Icon {
            icon: Icon::ChevronRight,
            x: inner.right() - 20.0,
            y: mid - 10.0,
            size: 20.0,
            color: ink_3,
        });
        right = inner.right() - 20.0 - 16.0;
    }
    if fans.is_empty() {
        return;
    }
    ui.hit(Rect::new(r.x, r.y, right + 16.0 - r.x, r.h), Action::ControlTab(Sub::Fans));
    let mut x = inner.x + widgets::section_label(ui, inner.x, mid - lh(11.0) / 2.0, ui.tr("Fans")) + 16.0;
    for fan in fans {
        let pct = crate::data::control::fan_percent(&s.printer, &fan.object);
        let name = ui.tr(fan_label(&fan.object));
        let value = if pct > 0.0 { format!("{pct:.0}%") } else { ui.tr("Off").to_string() };
        let (name_style, value_style) = (TextStyle::new(14.0, 400), TextStyle::new(15.0, BOLD));
        let w = 17.0 + 8.0 + ui.measure(name, &name_style) + 8.0 + ui.measure(&value, &value_style);
        if x + w > right {
            break;
        }
        let icon_color = if pct > 0.0 { accent_ink } else { ink_3 };
        ui.push(Step::Icon { icon: Icon::Fan, x, y: mid - 8.5, size: 17.0, color: icon_color });
        let tx = x + 17.0 + 8.0;
        widgets::text_runs(
            ui,
            tx,
            baseline(mid - lh(15.0) / 2.0, lh(15.0), 15.0),
            &[(name, name_style, ink_2, 0.0), (&value, value_style, if pct > 0.0 { ink } else { ink_3 }, 8.0)],
        );
        x += w + 16.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::color::Theme;
    use crate::gfx::text::Fonts;
    use crate::screens::{build, Look, Tab};
    use std::path::Path;

    fn offered(name: &str, edit: impl Fn(&mut State)) -> Vec<Action> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        let (mut s, v) = crate::fixture::load(&path).unwrap();
        edit(&mut s);
        let fonts = Fonts::new();
        let look = Look { theme: Theme::dark(None), logo: None, mark: None, big_mark: None };
        build(&s, &look, &v, &fonts, None).hits.into_iter().map(|(_, a)| a).collect()
    }

    #[test]
    fn home_offers_preheat_the_loaded_slots_buttons_and_the_fans() {
        let hits = offered("home-ready.json", |_| {});
        assert!(hits.contains(&Action::Preheat(preheat::Act::Open)));
        assert!(
            hits.contains(&Action::Slot(BoxAction::Unload(1))) && hits.contains(&Action::Slot(BoxAction::Eject(1)))
        );
        assert!(!hits.iter().any(|a| matches!(a, Action::Slot(BoxAction::Load(_)))), "1B is at the toolhead");
        assert!(hits.contains(&Action::ControlTab(Sub::Fans)));
        assert!(hits.contains(&Action::Box(BoxAction::Open(Some(0)))), "the Box heat opens Box 1");
    }

    #[test]
    fn last_print_uses_the_files_rail_and_keeps_print_again() {
        let files = |hits: &Vec<Action>| hits.iter().filter(|a| matches!(a, Action::Tab(Tab::Files))).count();
        let hits = offered("home-ready.json", |_| {});
        assert_eq!(files(&hits), 1, "Files is only in the navigation rail");
        assert!(hits.contains(&Action::PrintAgain("planter_ribbed.gcode".into())));

        let empty = offered("home-ready.json", |s| s.last_job = None);
        assert_eq!(files(&empty), 1);
        assert!(!empty.iter().any(|a| matches!(a, Action::PrintAgain(_))));
    }

    #[test]
    fn print_again_is_hidden_when_it_cant_start_the_last_print() {
        let again = |hits: &Vec<Action>| hits.iter().any(|a| matches!(a, Action::PrintAgain(_)));
        let copy = offered("home-ready.json", |s| {
            if let Some(job) = s.last_job.as_mut() {
                job.filename = "/home/mks/printer_data/plr/planter_ribbed.gcode".into();
            }
        });
        assert!(!again(&copy), "QIDI's power-loss copy outside the G-code folder isn't one to start");
        let shutdown = offered("home-ready.json", |s| s.printer.klippy = Klippy::Shutdown);
        assert!(!again(&shutdown), "no print can start while Klipper isn't ready");
        let gone = offered("home-ready.json", |s| {
            if let Some(job) = s.last_job.as_mut() {
                job.exists = false;
            }
        });
        assert!(!again(&gone), "the file printed is deleted or replaced");
    }

    #[test]
    fn dry_shows_between_prints_on_a_printer_that_dries_on_the_bed() {
        let open = Action::Dry(dry::Act::Open);
        let hits = offered("home-dry.json", |_| {});
        assert!(hits.contains(&open) && hits.contains(&Action::Preheat(preheat::Act::Open)));
        assert!(!offered("home-ready.json", |_| {}).contains(&open), "a printer without vo_bed_dry");
        for state in ["printing", "paused"] {
            let hits = offered("home-dry.json", |s| {
                s.printer.merge(&serde_json::json!({"print_stats": {"state": state, "filename": "a.gcode"}}))
            });
            assert!(!hits.contains(&open), "{state}");
        }
    }

    #[test]
    fn a_running_dry_shows_stop_and_hides_dry_preheat_and_print_again() {
        let hits = offered("home-drying.json", |_| {});
        assert!(hits.contains(&Action::Dry(dry::Act::Stop)));
        assert!(hits.contains(&Action::Control(control::Act::CoolDown)), "Cool down stays, and ends the dry");
        assert!(!hits.contains(&Action::Dry(dry::Act::Open)));
        assert!(!hits.contains(&Action::Preheat(preheat::Act::Open)));
        assert!(!hits.iter().any(|a| matches!(a, Action::PrintAgain(_))));
        // In the power-loss offer's place too.
        let hits = offered("home-drying.json", |s| {
            if let Some(job) = s.last_job.as_mut() {
                job.status = "interrupted".into();
                s.power_loss.layer = Some((job.job_id.clone(), Some(12)));
            }
        });
        assert!(hits.contains(&Action::Dry(dry::Act::Stop)));
        assert!(!hits.iter().any(|a| matches!(a, Action::PowerLoss(_))));
    }

    #[test]
    fn a_running_dry_hides_move_and_print_starts_elsewhere() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/home-drying.json");
        let (s, mut v) = crate::fixture::load(&path).unwrap();
        v.tab = Tab::Control;
        let fonts = Fonts::new();
        let look = Look { theme: Theme::dark(None), logo: None, mark: None, big_mark: None };
        let hits: Vec<Action> = build(&s, &look, &v, &fonts, None).hits.into_iter().map(|(_, a)| a).collect();
        assert!(!hits.contains(&Action::Control(control::Act::Sub(Sub::Move))));
        assert!(hits.contains(&Action::Control(control::Act::Sub(Sub::Fans))), "the other tabs stay");
        let setup = offered("print-setup-drying.json", |_| {});
        let start = Action::Files(crate::screens::files::FilesAction::Start);
        assert!(!setup.contains(&start));
        let setup = offered("print-setup-drying.json", |s| {
            s.printer.merge(&serde_json::json!({"vo_bed_dry": {"temperature": null, "end_time": null}}))
        });
        assert!(setup.contains(&start), "after the dry");
    }

    #[test]
    fn a_heater_with_a_target_turns_preheat_into_cool_down() {
        let hits = offered("home-heating.json", |_| {});
        assert!(hits.contains(&Action::Control(control::Act::CoolDown)));
        assert!(!hits.contains(&Action::Preheat(preheat::Act::Open)));
    }
}
