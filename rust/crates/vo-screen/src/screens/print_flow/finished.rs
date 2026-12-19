//! A finished, cancelled, or failed print (mockup `finished`, approved 2026-12-06): how it ended, the slicer's
//! picture, the print time against the slicer's estimate, the filament used, Print again and Done, and the heaters
//! with what each is doing as they cool.

use super::super::frame::CONTENT;
use super::super::printing;
use super::super::Action;
use super::{PrintAction, SlipPage};
use crate::data::format;
use crate::data::i18n::Language;
use crate::data::job::{Job, JobState};
use crate::data::printer::{trend, Heater, Klippy, Trend};
use crate::data::state::State;
use crate::gfx::geom::Rect;
use crate::gfx::icons::Icon;
use crate::gfx::text::{baseline, TextStyle};
use crate::ui::frame::Ui;
use crate::ui::step::Step;
use crate::ui::widgets::{self, lh, ButtonKind, Label, Tone, BOLD, CONTROL, SEMIBOLD};

const GAP: f32 = 12.0;
const COLUMN: f32 = 232.0;
const THUMB: f32 = 150.0;

/// How the print ended, as VO UI's job card says it, and the pill's tone.
pub fn ending(state: JobState) -> (&'static str, Tone) {
    match state {
        JobState::Complete => ("Finished", Tone::Good),
        JobState::Cancelled => ("Cancelled", Tone::Warn),
        _ => ("Stopped with an error", Tone::Bad),
    }
}

/// The two stats: (label, value, line under it).
pub fn stats(s: &State, job: &Job) -> [(String, String, String); 2] {
    let meta = s.meta.get(&job.filename);
    let slicer =
        meta.and_then(|m| m.estimated_time).filter(|e| *e > 0.0).map_or(String::new(), |e| match s.language() {
            crate::data::i18n::Language::Hungarian => {
                format!("Szeletelő szerint {}", format::duration(e, s.language()))
            }
            crate::data::i18n::Language::English => format!("Slicer said {}", format::duration(e, s.language())),
            crate::data::i18n::Language::Russian => {
                format!("По оценке слайсера: {}", format::duration(e, s.language()))
            }
            crate::data::i18n::Language::Chinese => {
                format!("切片软件预估 {}", format::duration(e, s.language()))
            }
            crate::data::i18n::Language::Japanese => {
                format!("スライサーの予測 {}", format::duration(e, s.language()))
            }
        });
    let total = meta.and_then(|m| m.filament_total).filter(|t| *t > 0.0);
    let used = if job.filament_used > 0.0 { Some(job.filament_used) } else { total };
    let length = used.map_or("—".to_string(), |mm| {
        if mm < 1000.0 {
            match s.language() {
                crate::data::i18n::Language::Hungarian => format!("{mm:.0} mm"),
                crate::data::i18n::Language::English => format!("{mm:.0} mm"),
                crate::data::i18n::Language::Russian => format!("{mm:.0} мм"),
                crate::data::i18n::Language::Chinese => format!("{mm:.0} mm"),
                crate::data::i18n::Language::Japanese => format!("{mm:.0} mm"),
            }
        } else {
            match s.language() {
                crate::data::i18n::Language::Hungarian => format!("{:.1} m", mm / 1000.0),
                crate::data::i18n::Language::English => format!("{:.1} m", mm / 1000.0),
                crate::data::i18n::Language::Russian => format!("{:.1} м", mm / 1000.0),
                crate::data::i18n::Language::Chinese => format!("{:.1} m", mm / 1000.0),
                crate::data::i18n::Language::Japanese => format!("{:.1} m", mm / 1000.0),
            }
        }
    });
    // The slicer's weight for the whole file, in proportion to what was used.
    let grams = match (meta.and_then(|m| m.filament_weight_total), total, used) {
        (Some(w), Some(t), Some(u)) => Some(w * (u / t).min(1.0)),
        (Some(w), None, _) if job.state == JobState::Complete => Some(w),
        _ => None,
    };
    let weight = grams.map_or(String::new(), |g| format::weight(g, s.language()));
    [
        (
            crate::data::i18n::text(s.language(), "Printing").into(),
            format::duration(job.print_duration, s.language()),
            slicer,
        ),
        (crate::data::i18n::text(s.language(), "Filament").into(), length, weight),
    ]
}

pub fn draw(ui: &mut Ui<Action>, s: &State, job: &Job) {
    let (card, column) = CONTENT.split_right(COLUMN, GAP);
    widgets::card(ui, card);
    let inner = card.inset(16.0);
    let t = ui.theme;
    let (ink, ink_2) = (t.ink, t.ink_2);

    // The title, and how it ended in a 14 px pill at the right.
    let (end, tone) = ending(job.state);
    let end = ui.tr(end);
    let style = TextStyle::new(14.0, CONTROL);
    let pill_w = 9.0 + ui.measure(end, &style) + 11.0;
    printing::title(ui, inner, s, job, Some(pill_w));
    pill(ui, inner.right() - pill_w, inner.y, end, tone);

    let pic = Rect::new(inner.x, inner.y + 51.0 + GAP, THUMB, THUMB);
    let fraction = if job.state == JobState::Complete { 1.0 } else { job.height_fraction() as f32 };
    printing::thumb_fill(ui, pic, s, &job.filename, fraction);
    let x = pic.right() + 16.0;
    let w = inner.right() - x;
    // Each stat is an 11 px label, an 18 px value (leading-tight), and a 13 px line; 12 between, centred by the picture.
    let one = lh(11.0) + 18.0 * 1.25 + lh(13.0);
    let mut y = pic.y + (THUMB - (2.0 * one + GAP)) / 2.0;
    for (k, v, sub) in stats(s, job) {
        widgets::section_label(ui, x, y, &k);
        widgets::text_fit(ui, x, y + lh(11.0), 18.0 * 1.25, &v, TextStyle::new(18.0, BOLD), ink, w);
        widgets::text_fit(ui, x, y + lh(11.0) + 22.5, lh(13.0), &sub, TextStyle::new(13.0, 400), ink_2, w);
        y += one + GAP;
    }

    let row = Rect::new(inner.x, inner.bottom() - 56.0, inner.w, 56.0);
    let message = s.printer.text("print_stats", "message").trim().to_string();
    if !message.is_empty() && job.state == JobState::Error {
        let top = pic.bottom() + GAP;
        let h = (row.y - GAP - top).min(8.0 + 2.0 * lh(14.0) + 8.0);
        printing::message_box(ui, Rect::new(inner.x, top, inner.w, h), &message, true);
    }
    let repeat = Label::new(ui.tr("Print again"), 16.0).icon(Icon::RotateCcw, 20.0);
    let first = ((row.w - GAP) / 2.0).max(repeat.width(ui));
    let (again, done) = row.split_left(first, GAP);
    // Print again only for a file in the G-code folder, and not while the bed dries. QIDI's power-loss copy outside
    // the folder isn't one to start, and a file deleted or replaced since isn't the one printed.
    let gone = s.last_job.as_ref().is_some_and(|j| j.filename == job.filename && !j.exists);
    if !job.filename.starts_with('/') && !gone && !crate::data::bed_dry::drying(&s.printer) {
        let action = Action::PrintAgain(job.filename.clone());
        widgets::button(ui, again, ButtonKind::Primary, repeat, action, s.printer.ready());
    }
    let label = Label::new(ui.tr("Done"), 16.0).icon(Icon::Check, 20.0);
    widgets::button(ui, done, ButtonKind::Plain, label, Action::Print(PrintAction::Done), s.printer.ready());

    heaters(ui, column, s);
}

/// A startup slip belongs to one run, even after Klipper clears the active file.
#[derive(Clone, Debug, PartialEq)]
pub struct Slip {
    filename: String,
    pub slipped: f64,
    motor: &'static str,
    cycles: u64,
    belt_mm: Option<f64>,
    started: Option<f64>,
    cancelled: Option<f64>,
}

impl Slip {
    pub fn read(s: &State) -> Option<Self> {
        let p = &s.printer;
        let report = p.get("vo_step_loss_monitor", "cancellation").as_object()?;
        let cancelled = report.get("cancelled").and_then(|v| v.as_f64());
        let state = p.text("print_stats", "state");
        if !s.connected
            || p.klippy != Klippy::Ready
            || !matches!((state, cancelled), ("printing" | "paused", None) | ("cancelled" | "standby", Some(_)))
        {
            return None;
        }
        let motor = match report.get("motor")?.as_str()? {
            "x" => "X",
            "y" => "Y",
            _ => return None,
        };
        Some(Self {
            filename: report.get("filename")?.as_str()?.to_owned(),
            slipped: report.get("slipped")?.as_f64()?,
            motor,
            cycles: report.get("cycles")?.as_u64()?,
            belt_mm: report.get("belt_mm").and_then(|v| v.as_f64()),
            started: report.get("started").and_then(|v| v.as_f64()),
            cancelled,
        })
    }

    pub fn matches(&self, job: &crate::data::job::PastJob) -> bool {
        self.filename == job.filename && job.end_time.is_some_and(|end| end >= self.slipped.floor())
    }

    fn cause(&self, s: &State) -> String {
        match s.language() {
            Language::Hungarian => format!("{} motor lépésvesztése", self.motor),
            Language::English => format!("{} motor lost steps", self.motor),
            Language::Russian => format!("Двигатель {} пропустил шаги", self.motor),
            Language::Chinese => format!("{} 电机丢步", self.motor),
            Language::Japanese => format!("{} モーターが脱調しました", self.motor),
        }
    }

    pub fn status(&self, s: &State) -> String {
        let lang = s.language();
        if self.cancelled.is_none() {
            return lang.select("Cancelling…", "Отмена печати…").into();
        }
        let outstanding =
            s.printer.get("vo_step_loss_monitor", "slipped_cycles").as_object().is_some_and(|axes| !axes.is_empty());
        if outstanding {
            lang.select("Home X and Y before moving", "Требуется базирование X и Y").into()
        } else {
            lang.select("Print cancelled", "Печать отменена").into()
        }
    }

    fn action(&self, page: SlipPage) -> Action {
        Action::Print(PrintAction::Slip(self.slipped, page))
    }

    pub fn draw(&self, ui: &mut Ui<Action>, s: &State, page: SlipPage) {
        let (card, column) = CONTENT.split_right(COLUMN, GAP);
        widgets::card(ui, card);
        heaters(ui, column, s);
        let t = ui.theme;
        let lang = s.language();
        let r = card.inset(16.0);
        let x = r.x;
        let line = |ui: &mut Ui<Action>, left, y, text: &str, size, weight, color| {
            widgets::text_fit(ui, left, y, lh(size), text, TextStyle::new(size, weight), color, r.right() - left);
        };
        ui.push(Step::Box { r: Rect::new(x, r.y, 44., 44.), radius: 12., fill: t.bad_tint, ring: None });
        ui.push(Step::Icon { icon: Icon::TriangleAlert, x: x + 8., y: r.y + 7., size: 28., color: t.bad });
        let title = if self.cancelled.is_some() {
            lang.select("Print cancelled automatically", "Печать отменена автоматически")
        } else {
            lang.select("Cancelling print automatically", "Принтер отменяет печать")
        };
        line(ui, x + 56., 81., title, 20., BOLD, t.bad);
        line(ui, x + 56., 109., &self.filename, 15., SEMIBOLD, t.ink_2);
        ui.push(Step::Box { r: Rect::new(x, 146., r.w, 1.), radius: 0., fill: t.line, ring: None });
        line(ui, x, 162., &self.cause(s), 23., BOLD, t.ink);
        let row = Rect::new(x, r.bottom() - 54., r.w, 54.);
        let (label, icon, next) = if page == SlipPage::Details {
            let cycles = format!("{} {}", lang.select("Missed step cycles:", "Пропущено циклов:"), self.cycles);
            let events = [
                (self.started, lang.select("Print started", "Начало печати")),
                (Some(self.slipped), cycles.as_str()),
                (self.cancelled, lang.select("Printer cancelled the print", "Принтер отменил печать")),
            ];
            for (i, (at, what)) in events.into_iter().enumerate() {
                let Some(at) = at else { continue };
                let y = 200. + i as f32 * 33.;
                let mut clock = format::clock(at, s.twelve_hour, lang);
                let end = clock.find(' ').unwrap_or(clock.len());
                clock.insert_str(end, &format!(":{:02}", at as u64 % 60));
                line(ui, x, y, &clock, 16., SEMIBOLD, t.ink_2);
                line(ui, x + 120., y, what, 16., SEMIBOLD, if i == 1 { t.bad } else { t.ink });
            }
            ui.push(Step::Box { r: Rect::new(x, 310., r.w, 71.), radius: 10., fill: t.inset, ring: None });
            if let Some(mm) = self.belt_mm {
                let belt = match lang {
                    Language::Hungarian => format!("Szíjelmozdulás: {mm:.1} mm"),
                    Language::English => format!("Equivalent belt travel: {mm:.1} mm"),
                    Language::Russian => format!("Ход ремня: {mm:.1} мм").replace('.', ","),
                    Language::Chinese => format!("等效皮带行程：{mm:.1} mm"),
                    Language::Japanese => format!("ベルトの移動量に換算：{mm:.1} mm"),
                };
                line(ui, x + 12., 320., &belt, 16., SEMIBOLD, t.ink);
            }
            line(
                ui,
                x + 12.,
                346.,
                lang.select("Actual toolhead shift unknown.", "Точное смещение головки неизвестно."),
                16.,
                400,
                t.ink_2,
            );
            (ui.tr("Back"), Icon::ArrowLeft, SlipPage::Result)
        } else {
            line(
                ui,
                x,
                201.,
                lang.select("The printer lost the toolhead position.", "Принтер потерял положение головки."),
                17.,
                400,
                t.ink_2,
            );
            line(ui, x, 226., lang.select("This print can't resume.", "Продолжить печать нельзя."), 17., 400, t.ink_2);
            ui.push(Step::Box { r: Rect::new(x, 270., r.w, 111.), radius: 10., fill: t.inset, ring: None });
            line(
                ui,
                x + 14.,
                281.,
                lang.select("Before moving the toolhead", "Перед перемещением головки"),
                17.,
                BOLD,
                t.ink,
            );
            line(
                ui,
                x + 14.,
                311.,
                lang.select("Make sure the toolhead path is clear.", "Убедитесь, что путь головки свободен."),
                16.,
                400,
                t.ink,
            );
            line(
                ui,
                x + 14.,
                337.,
                lang.select("Then home X and Y together.", "Затем выполните базирование X и Y."),
                16.,
                400,
                t.ink,
            );
            (lang.select("Details", "Подробнее"), Icon::Info, SlipPage::Details)
        };
        if self.cancelled.is_none() {
            line(
                ui,
                x,
                row.y + 14.,
                lang.select("Wait for the printer to stop.", "Дождитесь остановки принтера."),
                17.,
                SEMIBOLD,
                t.ink_2,
            );
            return;
        }
        let (left, right) = row.split_left((r.w - GAP) / 2., GAP);
        widgets::button(ui, left, ButtonKind::Plain, Label::new(label, 17.).icon(icon, 20.), self.action(next), true);
        let home = Label::new(ui.tr("Home"), 17.).icon(Icon::House, 20.);
        widgets::button(ui, right, ButtonKind::Primary, home, self.action(SlipPage::Home), true);
    }
}

/// `.pill` with 14 px text.
fn pill(ui: &mut Ui<Action>, x: f32, y: f32, s: &str, tone: Tone) {
    let t = ui.theme;
    let (fill, ink) = match tone {
        Tone::Good => (t.good_tint, t.good),
        Tone::Warn => (t.warn_tint, t.warn),
        Tone::Bad => (t.bad_tint, t.bad),
        Tone::Accent => (t.accent_tint, t.accent_ink),
        Tone::Muted => (t.inset, t.ink_2),
    };
    let style = TextStyle::new(14.0, CONTROL);
    let w = 9.0 + ui.measure(s, &style) + 11.0;
    let h = lh(14.0) + 8.0;
    ui.push(Step::Box { r: Rect::new(x, y, w, h), radius: h / 2.0, fill, ring: None });
    widgets::text(ui, x + 9.0, y + 4.0, lh(14.0), s, style, ink);
}

/// The mockup's `IdleRow` for each heater.
fn heaters(ui: &mut Ui<Action>, r: Rect, s: &State) {
    let list: Vec<Heater> = s.printer.heaters(false).into_iter().take(4).collect();
    if list.is_empty() {
        return;
    }
    let n = list.len() as f32;
    let h = (r.h - GAP * (n - 1.0)) / n;
    for (i, heater) in list.iter().enumerate() {
        idle_row(ui, Rect::new(r.x, r.y + i as f32 * (h + GAP), r.w, h), s, heater);
    }
}

fn idle_row(ui: &mut Ui<Action>, r: Rect, s: &State, h: &Heater) {
    let t = ui.theme;
    let (ink, ink_2, ink_3, accent_ink, color) = (t.ink, t.ink_2, t.ink_3, t.accent_ink, t.series(h.series));
    widgets::card(ui, r);
    ui.hit(r, Action::Temps);
    let inner = r.inset(12.0);
    let p = &s.printer;
    let temp = p.num(&h.object, "temperature");
    let target = p.num(&h.object, "target").unwrap_or(0.0);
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
        if target > 0.0 { (format!("→ {target:.0}°"), accent_ink) } else { (ui.tr("Off").into(), ink_3) };
    let style = TextStyle::new(13.0, 400);
    widgets::text_right(ui, inner.right(), inner.y + (21.0 - lh(13.0)) / 2.0, lh(13.0), &right, style, right_color);

    // The reading row (28 px, leading-none) spread between the name row and the 30 px sparkline.
    let free = (inner.h - 21.0 - 28.0 - 30.0).max(0.0) / 2.0;
    let base = baseline(inner.y + 21.0 + free, 28.0, 28.0);
    let reading = temp.map_or("—".to_string(), |v| format!("{v:.0}°"));
    let log = p.logs.get(&h.object);
    let doing = match log.and_then(|l| trend(&l.temps, target)) {
        Some(Trend::Holding) => ui.tr("Holding").to_string(),
        Some(Trend::Eta(secs)) => match s.language() {
            crate::data::i18n::Language::Hungarian => format!("Fűtés · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::English => format!("Heating · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Russian => format!("Нагрев · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Chinese => format!("加热 · {}", format::duration(secs, s.language())),
            crate::data::i18n::Language::Japanese => format!("加熱 · {}", format::duration(secs, s.language())),
        },
        Some(Trend::Rate(r)) if r < 0.0 => ui.tr("Cooling").to_string(),
        Some(Trend::Rate(_)) => ui.tr("Warming").to_string(),
        Some(Trend::Steady) => ui.tr("Steady").to_string(),
        None => String::new(),
    };
    widgets::text_runs(
        ui,
        inner.x,
        base,
        &[(&reading, TextStyle::new(28.0, BOLD), ink, 0.0), (&doing, TextStyle::new(13.0, 400), ink_3, 8.0)],
    );
    if let Some(log) = log {
        let spark = Rect::new(inner.x, inner.bottom() - 30.0, inner.w, 30.0);
        widgets::spark(ui, spark, log, color, (target > 0.0).then_some(target as f32), 10.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::job::FileMeta;
    use serde_json::json;

    #[test]
    fn print_time_and_filament() {
        let mut s = State::default();
        s.printer.merge(&json!({"print_stats": {"state": "complete", "filename": "a.gcode", "print_duration": 17160.0, "filament_used": 41200.0}}));
        s.meta.insert(
            "a.gcode".into(),
            FileMeta {
                estimated_time: Some(17460.0),
                filament_total: Some(41200.0),
                filament_weight_total: Some(122.0),
                ..FileMeta::default()
            },
        );
        let job = Job::read(&s.printer);
        let [time, filament] = stats(&s, &job);
        assert_eq!((time.1.as_str(), time.2.as_str()), ("4 h 46 m", "Slicer said 4 h 51 m"));
        assert_eq!((filament.1.as_str(), filament.2.as_str()), ("41.2 m", "122 g"));
        s.printer.merge(&json!({"print_stats": {"state": "cancelled", "filament_used": 20600.0}}));
        let [_, filament] = stats(&s, &Job::read(&s.printer));
        assert_eq!(filament.2, "61 g", "a cancelled print used part of the file's filament");
        assert_eq!(ending(JobState::Error).0, "Stopped with an error");
    }
}
