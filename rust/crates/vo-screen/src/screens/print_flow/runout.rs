//! Pick a replacement, then show one operation until printing resumes.
use super::super::frame::CONTENT;
use super::super::printing;
use super::super::Action;
use super::{PrintAction, PrintView, Runout};
use crate::data::i18n::Language;
use crate::data::state::State;
use crate::data::{
    box_model,
    printer::Printer,
    qbox::{self, Slot, EXTERNAL_SLOT},
};
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, BOLD, CONTROL};

use super::BUSY_AT_MOST;
use std::time::{Duration, Instant};

const GAP: f32 = 12.0;
const COLUMN: f32 = 232.0;

const PER_PAGE: usize = 4;

/// How long the card waits, after Moonraker answers a request, for the printer to report the work it started before
/// it offers the choices again. Status comes in batches a quarter second apart.
pub const ANSWER_GRACE: Duration = Duration::from_secs(2);

/// A continue or resume sent from the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub slot: usize,
    /// `VO_RUNOUT_CONTINUE`, not the print's Resume.
    pub load: bool,
    pub at: Instant,
    /// When Moonraker answered it without an error.
    pub answered: Option<Instant>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recovery {
    pub page: usize,
    pub pending: Option<Request>,
    pub refused: Option<String>,
    /// When the last request was sent, if neither an answer nor the printer's work came within [`BUSY_AT_MOST`].
    pub unconfirmed: Option<Instant>,
    pub disconnected: bool,
    pub frame_at: Option<Instant>,
    pub phase: u8,
}

impl Recovery {
    pub fn blocked(&self) -> bool {
        self.pending.is_some() || self.disconnected
    }

    /// Work the printer reports takes over from a request. A successful answer alone doesn't, since it can come before
    /// the status that shows the work.
    pub fn reported(&mut self, p: &Printer) {
        if self.disconnected {
            return;
        }
        let Some(r) = super::runout(p) else {
            *self = Self::default();
            return;
        };
        if r.working(p).is_some() {
            self.pending = None;
            self.refused = None;
            self.unconfirmed = None;
        }
    }

    /// When the pending request stops waiting: [`ANSWER_GRACE`] after its answer, or [`BUSY_AT_MOST`] after it was
    /// sent without one.
    fn deadline(&self) -> Option<Instant> {
        self.pending.map(|q| q.answered.map_or(q.at + BUSY_AT_MOST, |at| at + ANSWER_GRACE))
    }

    pub fn due(&self) -> Option<Instant> {
        self.frame_at.into_iter().chain(self.deadline()).min()
    }

    pub fn tick(&mut self, now: Instant, visible: bool, r: &Runout, p: &Printer) -> bool {
        let mut changed = false;
        if self.deadline().is_some_and(|at| now >= at) {
            // Answered with nothing to show, or not answered at all: the choices come back, and the operator decides.
            if let Some(q) = self.pending.take() {
                self.unconfirmed = q.answered.is_none().then_some(q.at);
            }
            changed = true;
        }
        let working = r.working(p).is_some();
        if !visible
            || self.disconnected
            || !(working || self.pending.is_some())
            || r.task(p).is_some_and(|task| task.paused)
        {
            self.frame_at = None;
        } else if self.frame_at.is_none_or(|at| now >= at) {
            self.phase = (self.phase + 1) % 16;
            self.frame_at = Some(now + Duration::from_millis(125));
            return true;
        }
        changed
    }
}

impl Runout {
    /// Whether the print's Resume can still help, as VO UI's `retryOffered`. It reloads the slot that ran out, so after
    /// a Box slot runout it needs filament at that slot's inlet, and it shows only when the slot isn't already offered
    /// as a new spool. After an external spool runout Resume is how the print carries on. It also shows when the
    /// running tool now prints from another slot that's loaded at the toolhead (`loaded`), as after a Box load during
    /// the pause.
    pub fn retry_offered(&self, present: bool, loaded: Option<usize>) -> bool {
        self.external()
            || (present && !self.choices.contains(&self.slot))
            || (self.resume_slot != self.slot && loaded == Some(self.resume_slot))
    }

    pub fn working(&self, p: &Printer) -> Option<usize> {
        self.continuing
            .or_else(|| (p.get("vo_pause_timeout", "resuming").as_bool() == Some(true)).then_some(self.resume_slot))
    }

    /// What Resume does when it needs saying beside its button: it carries on from another slot than the one that ran
    /// out, or from a tangled slot once its filament is freed. None when the button says it.
    fn resume_note(&self, language: Language) -> Option<String> {
        let slot = qbox::slot_label(self.resume_slot);
        if self.resume_slot != self.slot {
            return Some(match language {
                Language::Hungarian => format!("Folytatás innen: {slot}."),
                Language::English => format!("Resume carries on from {slot}."),
                Language::Russian => format!("«Продолжить» продолжит печать с {slot}."),
                Language::Chinese => format!("继续后将从 {slot} 接着打印。"),
                Language::Japanese => format!("再開すると {slot} から続けます。"),
            });
        }
        self.tangled.then(|| match language {
            Language::Hungarian => format!("Szabadítsd ki a szálat ({slot}), majd folytasd."),
            Language::English => format!("Free {slot}'s filament, then Resume carries on from it."),
            Language::Russian => format!("Освободите филамент {slot}, и «Продолжить» продолжит печать с него."),
            Language::Chinese => format!("先松开 {slot} 的耗材，然后继续即可从该槽位接着打印。"),
            Language::Japanese => format!("{slot} のフィラメントの絡まりを解くと、再開でそこから続けます。"),
        })
    }

    pub fn task(&self, p: &Printer) -> Option<box_model::Task> {
        let slot = self.continuing?;
        box_model::task(p).filter(|t| box_model::step_slot(p, t.step.as_deref()) == Some(slot))
    }
}

/// What the card says when no Box slot is offered.
fn none_offered(r: &Runout, language: crate::data::i18n::Language) -> String {
    // After a Box slot runout the external spool may still be offered below.
    if !r.external() && r.choices.contains(&EXTERNAL_SLOT) {
        return match (language, r.family.as_str()) {
            (crate::data::i18n::Language::Hungarian, "") => {
                "Egyik Box-helyen sincs szál. Tölts be egy tekercset a Boxba, vagy folytasd a külső tekercsről.".into()
            }
            (crate::data::i18n::Language::Hungarian, family) => {
                format!("Egyik betöltött helyen sincs {family}. Tölts be egy tekercset a Boxba, vagy folytasd a külső tekercsről.")
            }
            (crate::data::i18n::Language::Russian, "") => {
                "Ни в одном слоте Box нет филамента. Вставьте катушку в Box или продолжите с внешней катушки.".into()
            }
            (crate::data::i18n::Language::Russian, family) => {
                format!("Ни в одном загруженном слоте нет {family}. Вставьте катушку в Box или продолжите с внешней катушки.")
            }
            (crate::data::i18n::Language::Chinese, "") => {
                "Box 槽位均无耗材。请将料盘装入 Box，或从外置料盘继续。".into()
            }
            (crate::data::i18n::Language::Japanese, "") => {
                "Box のどのスロットにもフィラメントがありません。Box にスプールをロードするか、外部スプールから続行してください。".into()
            }
            (crate::data::i18n::Language::Chinese, family) => {
                format!("已加载的槽位中没有 {family}。请将料盘装入 Box，或从外置料盘继续。")
            }
            (crate::data::i18n::Language::Japanese, family) => {
                format!("ロード済みのスロットに {family} がありません。Box にスプールをロードするか、外部スプールから続行してください。")
            }
            (_, "") => {
                "No Box slot holds filament. Load a spool into the Box, or continue from the external spool.".into()
            }
            (_, family) => {
                format!(
                    "No loaded slot holds {family}. Load a spool into the Box, or continue from the external spool."
                )
            }
        };
    }
    match (language, r.external(), r.family.as_str()) {
        (crate::data::i18n::Language::Hungarian, true, "") => {
            "Egyik Box-helyen sincs szál. Töltsd be a külső tekercset, majd folytasd.".into()
        }
        (crate::data::i18n::Language::Hungarian, true, family) => {
            format!("Egyik Box-helyen sincs {family}. Töltsd be a külső tekercset, majd folytasd.")
        }
        (crate::data::i18n::Language::Hungarian, false, "") => {
            "Egyik Box-helyen sincs szál. A folytatáshoz tölts be egy tekercset.".into()
        }
        (crate::data::i18n::Language::Hungarian, false, family) => {
            format!("Egyik betöltött helyen sincs {family}. A folytatáshoz tölts be egy tekercset.")
        }
        (crate::data::i18n::Language::Russian, true, "") => {
            "Ни в одном слоте Box нет филамента. Загрузите внешнюю катушку и продолжите.".into()
        }
        (crate::data::i18n::Language::Russian, true, family) => {
            format!("Ни в одном слоте Box нет {family}. Загрузите внешнюю катушку и продолжите.")
        }
        (crate::data::i18n::Language::Russian, false, "") => {
            "Ни в одном слоте Box нет филамента. Загрузите катушку, чтобы продолжить.".into()
        }
        (crate::data::i18n::Language::Russian, false, family) => {
            format!("Ни в одном загруженном слоте нет {family}. Загрузите катушку, чтобы продолжить.")
        }
        (crate::data::i18n::Language::Chinese, true, "") => "Box 槽位均无耗材。请装入外置料盘，然后继续。".into(),
        (crate::data::i18n::Language::Japanese, true, "") => {
            "Box のどのスロットにもフィラメントがありません。外部スプールをロードしてから再開してください。".into()
        }
        (crate::data::i18n::Language::Chinese, true, family) => {
            format!("Box 槽位均无 {family}。请装入外置料盘，然后继续。")
        }
        (crate::data::i18n::Language::Japanese, true, family) => {
            format!("Box のどのスロットにも {family} がありません。外部スプールをロードしてから再開してください。")
        }
        (crate::data::i18n::Language::Chinese, false, "") => "Box 槽位均无耗材。请装入料盘以继续。".into(),
        (crate::data::i18n::Language::Japanese, false, "") => {
            "Box のどのスロットにもフィラメントがありません。スプールをロードして再開してください。".into()
        }
        (crate::data::i18n::Language::Chinese, false, family) => {
            format!("已加载的槽位中没有 {family}。请装入料盘以继续。")
        }
        (crate::data::i18n::Language::Japanese, false, family) => {
            format!("ロード済みのスロットに {family} がありません。スプールをロードして再開してください。")
        }
        (_, true, "") => "No Box slot holds filament. Load the external spool and resume.".into(),
        (_, true, family) => format!("No Box slot holds {family}. Load the external spool and resume."),
        (_, false, "") => "No Box slot holds filament. Load a spool to continue.".into(),
        (_, false, family) => format!("No loaded slot holds {family}. Load a spool to continue."),
    }
}

pub fn draw(ui: &mut Ui<Action>, s: &State, view: &PrintView, r: &Runout) {
    let (card, column) = CONTENT.split_right(COLUMN, GAP);
    widgets::card(ui, card);
    printing::heater_column(ui, column, s);
    let (inner, footer) = card.inset(16.0).split_bottom(54.0, 10.0);
    printing::tune_cancel(ui, footer, s);
    let p = &s.printer;
    let b = qbox::derive(p);
    let v = &view.recovery;
    let working = r.working(p);
    if let Some(slot) = working.or(v.pending.map(|q| q.slot)) {
        let chosen = b.slot(slot);
        let live = working.is_some();
        let title = if live { ui.tr("Resuming print") } else { ui.tr("Spool selected") };
        let center = |ui: &mut Ui<Action>, y: f32, text: &str, size, weight, color| {
            let style = TextStyle::new(size, weight);
            let text = ui.fit(text, &style, inner.w);
            let width = ui.measure(&text, &style);
            widgets::text(
                ui,
                inner.center_x() - width / 2.0,
                inner.y + y - lh(size) / 2.0,
                lh(size),
                &text,
                style,
                color,
            );
        };
        let t = ui.theme;
        center(ui, 24.0, title, 22.0, BOLD, t.ink);
        let (cx, cy) = (inner.center_x(), inner.y + 126.0);
        widgets::spool(ui, cx, cy, 112.0, chosen.and_then(|sl| sl.color), true, false);
        center(ui, 126.0, &qbox::slot_label(slot), 22.0, BOLD, t.ink);
        if !r.task(p).is_some_and(|task| task.paused) {
            let angle = v.phase as f32 * std::f32::consts::TAU / 16.0;
            let points = (0..=16)
                .map(|i| {
                    let a = angle + i as f32 * 0.1;
                    (cx + 65.0 * a.cos(), cy + 65.0 * a.sin())
                })
                .collect();
            ui.push(Step::Polyline { points, color: t.accent, width: 4.0, dash: None });
        }
        let name = if slot == EXTERNAL_SLOT {
            ui.tr("External spool")
        } else {
            chosen.and_then(|sl| sl.name.as_deref().or(sl.kind.as_deref())).unwrap_or("")
        };
        center(ui, 216.0, name, 17.0, CONTROL, t.ink_2);
        let task = r.task(p).filter(|_| live);
        let status = if !live {
            ui.tr("Waiting for the printer").to_owned()
        } else if let Some(task) = &task {
            box_model::task_text(p, task, s.language())
        } else {
            ui.tr("Preparing to resume").to_owned()
        };
        let style = TextStyle::new(18.0, BOLD);
        let lines = widgets::wrap(ui, &status, &style, inner.w, 2);
        for (i, line) in lines.iter().enumerate() {
            center(ui, 244.0 + i as f32 * 23.0, line, 18.0, BOLD, t.ink);
        }
        // Only a load from the external spool waits for the operator. A plain Resume loads nothing new.
        let external_load = if live {
            r.continuing == Some(EXTERNAL_SLOT)
        } else {
            v.pending.is_some_and(|q| q.load && q.slot == EXTERNAL_SLOT)
        };
        if external_load {
            center(ui, 291.0, ui.tr("Push its filament in when the nozzle is hot"), 14.0, CONTROL, t.ink_2);
        } else if let Some(reading) = task.as_ref().and_then(|task| box_model::nozzle_reading(p, task)) {
            center(ui, 291.0, &reading, 17.0, CONTROL, t.ink_2);
        }
        return;
    }
    let t = ui.theme;
    let area = if r.retry_offered(b.slot(r.slot).is_some_and(|sl| sl.present), b.loaded) {
        let note = r.resume_note(s.language());
        let label = if r.external() || note.is_some() {
            ui.tr("Resume print").to_string()
        } else {
            let slot = qbox::slot_label(r.slot);
            match s.language() {
                Language::Hungarian => format!("{slot} újra"),
                Language::English => format!("Try {slot} again"),
                Language::Russian => format!("Повторить попытку с {slot}"),
                Language::Chinese => format!("重试 {slot}"),
                Language::Japanese => format!("{slot} をもう一度試す"),
            }
        };
        let label = Label::new(&label, 15.0).icon(Icon::RotateCcw, 19.0);
        let action = Action::Print(PrintAction::RetryRunout);
        match note {
            None => {
                let (area, retry) = inner.split_bottom(47.0, 9.0);
                widgets::button(ui, retry, ButtonKind::Plain, label, action, true);
                area
            }
            // Where Resume carries on from, beside the button and as tall as it needs.
            Some(note) => {
                let style = TextStyle::new(14.0, CONTROL);
                let button_w = (label.width(ui) + 24.0).min(inner.w / 2.0).round();
                let text_w = inner.w - button_w - GAP;
                let lines = widgets::wrap(ui, &note, &style, text_w, 3);
                let h = (lines.len() as f32 * 18.0).max(47.0);
                let (area, row) = inner.split_bottom(h, 9.0);
                let top = row.center_y() - lines.len() as f32 * 9.0;
                for (i, line) in lines.iter().enumerate() {
                    widgets::text(ui, row.x, top + i as f32 * 18.0, 18.0, line, style, t.ink_2);
                }
                let button = Rect::new(row.right() - button_w, row.center_y() - 23.5, button_w, 47.0);
                widgets::button(ui, button, ButtonKind::Plain, label, action, true);
                area
            }
        }
    } else {
        inner
    };
    let area = if r.choices.contains(&EXTERNAL_SLOT) {
        let (area, ext) = area.split_bottom(58.0, 8.0);
        if let Some(slot) = b.slot(EXTERNAL_SLOT) {
            choice(ui, ext, slot, r);
        }
        area
    } else {
        area
    };
    let slots: Vec<_> = r.choices.iter().filter(|i| **i != EXTERNAL_SLOT).filter_map(|i| b.slot(*i)).collect();
    let pages = slots.len().div_ceil(PER_PAGE);
    let page = v.page.min(pages.saturating_sub(1));
    // After a tangle, picking a slot unloads the tangled one first.
    let area = if r.tangled && !slots.is_empty() {
        let (area, note) = area.split_bottom(lh(14.0), 6.0);
        let text = match s.language() {
            Language::Hungarian => format!("Folytatás előtt visszahúzza a szálat innen: {}.", qbox::slot_label(r.slot)),
            Language::English => format!("Continuing unloads {} first.", qbox::slot_label(r.slot)),
            Language::Russian => format!("Перед продолжением {} будет выгружен.", qbox::slot_label(r.slot)),
            Language::Chinese => format!("继续前会先卸载 {}。", qbox::slot_label(r.slot)),
            Language::Japanese => format!("続行すると、先に {} をアンロードします。", qbox::slot_label(r.slot)),
        };
        widgets::text_fit(ui, note.x, note.y, note.h, &text, TextStyle::new(14.0, CONTROL), t.ink_2, note.w);
        area
    } else {
        area
    };
    let error = v.refused.as_deref().unwrap_or(&r.error);
    let (message, color) = if !error.is_empty() {
        (error, t.bad)
    } else if v.unconfirmed.is_some() {
        (ui.tr("The printer hasn't confirmed the request"), t.warn)
    } else {
        ("", t.ink)
    };
    let width = if pages > 1 { area.w - 146.0 } else { area.w };
    // A tangle's hint says what happened and how to go on, in as many lines as it takes.
    let tangle_hint = (r.tangled && !r.family.is_empty() && message.is_empty() && !slots.is_empty()).then(|| {
        let text = match s.language() {
            Language::Hungarian => {
                format!(
                    "A tekercs elakadhatott vagy összegabalyodhatott. Folytasd bármilyen színű {} szállal.",
                    r.family
                )
            }
            Language::English => {
                format!("Its spool may be tangled or stuck. Continue from a {} slot in any color.", r.family)
            }
            Language::Russian => {
                format!("Возможно, катушка запуталась или застряла. Продолжите со слота с {} любого цвета.", r.family)
            }
            Language::Chinese => {
                format!("该料盘可能缠绕或卡住。可从任意颜色的 {} 槽位继续。", r.family)
            }
            Language::Japanese => {
                format!("スプールが絡まっているか、引っかかっている可能性があります。色を問わず {} のスロットから続行できます。", r.family)
            }
        };
        widgets::wrap(ui, &text, &TextStyle::new(14.0, CONTROL), width, 3)
    });
    let header_h = tangle_hint.as_ref().map_or(54.0, |lines| (29.0 + lines.len() as f32 * 18.0).max(54.0));
    let (header, grid) = area.split_top(header_h, 8.0);
    if pages > 1 {
        let (x, y) = (header.right() - 138.0, header.y);
        for (offset, icon, to) in [
            (0.0, Icon::ArrowLeft, page.checked_sub(1)),
            (94.0, Icon::ArrowRight, (page + 1 < pages).then_some(page + 1)),
        ] {
            if let Some(to) = to {
                widgets::button(
                    ui,
                    Rect::new(x + offset, y, 44.0, 44.0),
                    ButtonKind::Plain,
                    Label::new("", 15.0).icon(icon, 20.0),
                    Action::Print(PrintAction::SpoolPage(to)),
                    true,
                );
            }
        }
        widgets::centered_label(
            ui,
            Rect::new(x + 44.0, y, 50.0, 44.0),
            &Label::new(&format!("{}/{}", page + 1, pages), 14.0),
            CONTROL,
            0.0,
            t.ink,
        );
    }
    // An external spool's replacement loads through the hub, which the operator needs to know before picking a slot,
    // with or without a message above.
    let hub = r.external() && !slots.is_empty();

    if message.is_empty() {
        widgets::text_fit(
            ui,
            header.x,
            header.y,
            26.0,
            ui.tr("Choose a spool"),
            TextStyle::new(21.0, BOLD),
            t.ink,
            width,
        );
    } else {
        let style = TextStyle::new(14.0, CONTROL);
        for (i, line) in widgets::wrap(ui, message, &style, width, if hub { 2 } else { 3 }).iter().enumerate() {
            widgets::text(ui, header.x, header.y + i as f32 * 18.0, 18.0, line, style, color);
        }
        if hub {
            let note = ui.tr("Feed through the Box hub");
            widgets::text_fit(ui, header.x, header.y + 36.0, 18.0, note, style, t.ink_2, width);
        }
    }
    if slots.is_empty() {
        // As tall as its text, not the whole grid.
        let text = none_offered(r, s.language());
        let lines = widgets::wrap(ui, &text, &TextStyle::new(14.0, 400), grid.w - 24.0, 3).len();
        let h = (16.0 + lines as f32 * lh(14.0)).min(grid.h);
        printing::message_box(ui, Rect::new(grid.x, grid.y, grid.w, h), &text, false);
        return;
    }
    let hint = if hub {
        ui.tr("Feed through the Box hub")
    } else if r.family.is_empty() {
        ui.tr("Check the material first")
    } else {
        ui.tr("Load and resume")
    };
    if let Some(lines) = &tangle_hint {
        let style = TextStyle::new(14.0, CONTROL);
        for (i, line) in lines.iter().enumerate() {
            widgets::text(ui, header.x, header.y + 29.0 + i as f32 * 18.0, 18.0, line, style, t.ink_2);
        }
    } else if message.is_empty() {
        widgets::text_fit(ui, header.x, header.y + 29.0, 22.0, hint, TextStyle::new(14.0, CONTROL), t.ink_2, width);
    }
    let visible = &slots[page * PER_PAGE..];
    let w = if visible.len() == 1 { grid.w } else { (grid.w - 10.0) / 2.0 };
    let h = (grid.h - 8.0) / 2.0;
    for (i, slot) in visible.iter().take(PER_PAGE).enumerate() {
        let rect = Rect::new(grid.x + (i % 2) as f32 * (w + 10.0), grid.y + (i / 2) as f32 * (h + 8.0), w, h);
        choice(ui, rect, slot, r);
    }
}

fn choice(ui: &mut Ui<Action>, rect: Rect, slot: &Slot, r: &Runout) {
    let suggested = r.suggested == Some(slot.index);
    let action = Action::Print(PrintAction::Continue(slot.index));
    let kind = if suggested && !ui.is_pressed(&action) { ButtonKind::On } else { ButtonKind::Plain };
    widgets::button(ui, rect, kind, Label::new("", 15.0), action, true);
    let t = ui.theme;
    let external = slot.index == EXTERNAL_SLOT;
    widgets::spool(ui, rect.x + 32.0, rect.center_y(), 46.0, slot.color, !external && slot.present, false);
    let title = if external {
        ui.tr("External spool").to_owned()
    } else if let Some(kind) = &slot.kind {
        format!("{} · {kind}", slot.label)
    } else {
        slot.label.clone()
    };
    let sub = if external {
        ui.tr("Push its filament in when the nozzle is hot")
    } else if slot.index == r.slot {
        ui.tr("New spool")
    } else if suggested {
        ui.tr("Suggested")
    } else {
        slot.name.as_deref().or(slot.vendor.as_deref()).unwrap_or("")
    };
    let x = rect.x + 64.0;
    let w = rect.w - 74.0;
    let y = rect.center_y();
    widgets::text_fit(
        ui,
        x,
        if sub.is_empty() { y - 11.0 } else { y - 22.0 },
        22.0,
        &title,
        TextStyle::new(17.0, BOLD),
        t.ink,
        w,
    );
    widgets::text_fit(
        ui,
        x,
        y + 1.0,
        20.0,
        sub,
        TextStyle::new(14.0, CONTROL),
        if suggested { t.accent_ink } else { t.ink_2 },
        w,
    );
}
