//! The screensavers (mockups `saver-*`, approved 2026-12-07): what the VO screen shows between prints once it has
//! slept. Off turns the backlight off and draws black; Clock is standby; Logo, Gallery, Spools, Stats, and Rain are the
//! fun ones; Image is the operator's own picture, filling the screen.
//!
//! The point of a screensaver is that nothing stays lit in one place, so nothing burns into the panel. Image is the
//! exception: the operator chose a picture that stands still. Logo bounces
//! with Clock, and Rain falls. Gallery, Spools, and Stats keep still between moves but drift as a whole ([`drift`]): every
//! minute they step a few pixels along a path that crosses all the room they have, and Gallery, Spools, and Stats also
//! swap sides or rows as they go, so even their largest shapes move across the panel over the hours.
//!
//! Each is drawn from the state and the time alone, so a frame is the same however it was reached, and [`key`] and
//! [`interval`] say when it next changes.

use super::{standby, status_line, Look};
use crate::data::format;
use crate::data::qbox::Slot;
use crate::data::saver::{self, GalleryItem};
use crate::data::state::State;
use crate::data::system::Saver;
use crate::gfx::color::Color;
use crate::gfx::geom::Rect;
use crate::gfx::hash::FxHasher;
use crate::gfx::icons::Icon;
use crate::gfx::text::TextStyle;
use crate::ui::frame::Ui;
use crate::ui::step::{ShelfSpool, Step};
use crate::ui::widgets::{self, lh, BOLD, REGULAR, SEMIBOLD};
use std::hash::{Hash, Hasher};

/// The accents Logo moves through, VO UI's palette.
const PALETTE: [u32; 8] = [0xf0b158, 0xc94558, 0x30a6a6, 0x3f82cf, 0x8b5ec9, 0x3ea35f, 0xd161a2, 0x6f819b];
/// Logo's speed in pixels a second, and how often its place steps. The VO screen draws Logo once a second, with the
/// charts' sample, so on the panel it moves a second's steps at a time.
const LOGO_SPEED: f64 = 28.0;
const LOGO_FPS: f64 = 10.0;
/// Clock's horizontal speed in pixels a second, and its frames a second, drawn on a timer of its own: a step of 3
/// pixels across. Each frame redraws the whole clock, about 0.17% of a core on the Smart 5 (0.90% in all at 4 frames
/// a second, measured 2026-12-10), so the frame rate is what keeps standby under its 1% budget; the speed keeps the
/// steps small at that rate.
const CLOCK_SPEED: f64 = 12.0;
pub const CLOCK_FPS: f64 = 4.0;
/// How long the Gallery shows each print.
const SLIDE: f64 = 20.0;
/// Spools' hubs turn this many degrees a second, in steps this many times a second (drawn once a second, as Logo).
const HUB_TURN: f64 = 12.0;
const SPOOL_FPS: f64 = 2.0;
/// Rain's steps a second; each column's head moves down one line a step, and a frame, drawn once a second as Logo's,
/// shows a second's steps. Lines 24 px apart keep each line's redraw from taking in its neighbours.
const RAIN_FPS: f64 = 6.0;
const RAIN_STEP: f32 = 24.0;
/// How often Spools swap their rows and Stats its layout and the order of its numbers.
const SWAP: f64 = 4.0 * 60.0;
/// How often Rain's label moves to the next corner.
const CORNER: f64 = 5.0 * 60.0;

/// The saver the VO screen shows: the operator's choice, or the clock when that choice has nothing to show yet.
pub fn shown(s: &State) -> Saver {
    match s.system.prefs.screensaver {
        Saver::Gallery if s.saver.gallery.is_empty() => Saver::Clock,
        Saver::Spools if box_count(s) == 0 => Saver::Clock,
        Saver::Stats if s.saver.totals.is_none_or(|t| t.jobs == 0) => Saver::Clock,
        Saver::Rain if s.saver.rain.is_none() => Saver::Clock,
        Saver::Image if s.saver.image_missing() => Saver::Clock,
        saver => saver,
    }
}

/// How many Boxes there are, without working out the whole Box, which [`shown`] would otherwise do every frame.
fn box_count(s: &State) -> usize {
    crate::data::qbox::box_count(&s.printer)
}

/// A triangle wave from 0 up to 1 and back over `period` seconds.
fn tri(t: f64, period: f64) -> f32 {
    let p = (t / period).rem_euclid(1.0);
    (if p < 0.5 { p * 2.0 } else { 2.0 - p * 2.0 }) as f32
}

/// The drift every still screensaver makes: an offset within ±`ax` and ±`ay` that steps once a minute along a path
/// whose two periods share no factor, so over the hours it crosses the whole box rather than retracing one line.
pub fn drift(now: f64, ax: f32, ay: f32) -> (f32, f32) {
    let t = (now / 60.0).floor() * 60.0;
    let x = (tri(t, 47.0 * 60.0) * 2.0 - 1.0) * ax.max(0.0);
    let y = (tri(t, 29.0 * 60.0) * 2.0 - 1.0) * ay.max(0.0);
    (x.round(), y.round())
}

/// A small, stable hash of `n` for spreading things out.
fn spread(n: u64) -> u64 {
    let mut x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 32)
}

/// How often the saver's drawing steps, when it steps more than once a minute.
pub fn interval(saver: Saver) -> Option<f64> {
    match saver {
        Saver::Clock => Some(1.0 / CLOCK_FPS),
        Saver::Logo => Some(1.0 / LOGO_FPS),
        Saver::Spools => Some(1.0 / SPOOL_FPS),
        Saver::Rain => Some(1.0 / RAIN_FPS),
        // The Gallery's line fills a step a second.
        Saver::Gallery => Some(1.0),
        Saver::Off | Saver::Stats | Saver::Image => None,
    }
}

/// A hash of everything the saver draws: when it changes, so does the screen.
pub fn key(s: &State, look: &Look) -> u64 {
    let saver = shown(s);
    let mut h = FxHasher::default();
    saver.hash(&mut h);
    match interval(saver) {
        Some(every) => ((s.now / every).floor() as i64).hash(&mut h),
        None => ((s.now / 60.0).floor() as i64).hash(&mut h),
    }
    match saver {
        Saver::Off => {}
        Saver::Clock => standby::key(s, look).hash(&mut h),
        Saver::Logo => (s.identity.title(), status_line(s)).hash(&mut h),
        Saver::Stats => {
            s.saver.totals.map(|t| (t.jobs, t.print_time.to_bits(), t.filament.to_bits())).hash(&mut h);
            s.saver.week.map(|w| w.map(f64::to_bits)).hash(&mut h);
        }
        Saver::Image => s.saver.image().map(|img| img.id).hash(&mut h),
        // Each frame of these differs from the last; the Gallery's also when a picture comes or goes.
        Saver::Gallery | Saver::Spools | Saver::Rain => {
            let mut ids: Vec<u64> = s.saver.pictures.values().map(|p| p.id).collect();
            ids.sort_unstable();
            ids.hash(&mut h)
        }
    }
    h.finish()
}

pub fn draw<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State, look: &Look) {
    draw_as(ui, s, look, shown(s));
}

/// `saver` as it looks now, whether or not it has anything to show (the screensaver page draws each one).
pub fn draw_as<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State, look: &Look, saver: Saver) {
    let screen = Rect::new(0.0, 0.0, 800.0, 480.0);
    if saver == Saver::Clock {
        let (dx, dy) = standby::room(ui, s, look);
        // Steps at the frame rate and on whole pixels, so a frame is the same however it was reached.
        let t = (s.now * CLOCK_FPS).floor() / CLOCK_FPS;
        let x = ((tri(t, 4.0 * dx.max(1.0) as f64 / CLOCK_SPEED) * 2.0 - 1.0) * dx).round();
        let y = ((tri(t, 4.0 * dy.max(1.0) as f64 / CLOCK_SPEED * 1.37) * 2.0 - 1.0) * dy).round();
        standby::draw_at(ui, s, look, x, y);
        return;
    }
    ui.push(Step::Box { r: screen, radius: 0.0, fill: Color::BLACK, ring: None });
    match saver {
        Saver::Off | Saver::Clock => {}
        Saver::Logo => logo(ui, s, look),
        Saver::Gallery => gallery(ui, s),
        Saver::Spools => spools(ui, s),
        Saver::Stats => stats(ui, s),
        Saver::Rain => rain(ui, s),
        Saver::Image => image(ui, s),
    }
}

// ---- Image: the operator's picture, filling the screen and standing still ---------------------------------------

/// The picture, centred on black, which shows only around one that isn't the screen's shape. Black until it's
/// decoded.
fn image<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State) {
    let Some(img) = s.saver.image() else { return };
    let (w, h) = (img.width as f32, img.height as f32);
    let (x, y) = (((800.0 - w) / 2.0).round(), ((480.0 - h) / 2.0).round());
    let clip = Rect::new(x, y, w, h);
    ui.push(Step::Image { image: img.clone(), x: x as i32, y: y as i32, clip, radii: [0.0; 4], opacity: 1.0 });
}

// ---- Logo: the icon and name bounce around the screen, taking the next accent at each bounce ----------------------

fn logo<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State, look: &Look) {
    let t = ui.theme;
    let name = s.identity.title();
    let name_style = TextStyle::new(38.0, BOLD);
    let sub = format!("{} · {}", format::clock(s.now, s.twelve_hour, s.language()), status_line(s));
    let sub_style = TextStyle::new(19.0, SEMIBOLD);
    let tw = ui.measure(name, &name_style).max(ui.measure(&sub, &sub_style)).min(560.0);
    let (bw, bh) = (92.0 + 16.0 + tw, 92.0);
    let (rx, ry) = ((800.0 - bw).max(1.0) as f64, (480.0 - bh));
    // Steps at the frame rate, so a frame is the same however it was reached.
    let tt = (s.now * LOGO_FPS).floor() / LOGO_FPS;
    let (px, py) = (2.0 * rx / LOGO_SPEED, 2.0 * ry / LOGO_SPEED * 1.37);
    let x = (tri(tt, px) as f64 * rx).round() as f32;
    let y = (tri(tt, py) as f64 * ry).round() as f32;
    let bounces = (tt / (px / 2.0)).floor() as i64 + (tt / (py / 2.0)).floor() as i64;
    let color = Color::hex(PALETTE[bounces.rem_euclid(PALETTE.len() as i64) as usize]);

    let tile = Rect::new(x, y, 92.0, 92.0);
    ui.push(Step::Box {
        r: tile,
        radius: 26.0,
        fill: color.with_alpha(0.16).over(Color::BLACK),
        ring: Some(crate::ui::step::Ring::inset(color.with_alpha(0.55).over(Color::BLACK), 1.5)),
    });
    if let Some(mark) = &look.big_mark {
        let (w, h) = (mark.width as f32, mark.height as f32);
        let (ix, iy) = ((tile.center_x() - w / 2.0).round(), (tile.center_y() - h / 2.0).round());
        let clip = Rect::new(ix, iy, w, h);
        ui.push(Step::Image { image: mark.clone(), x: ix as i32, y: iy as i32, clip, radii: [0.0; 4], opacity: 1.0 });
    }
    let tx = x + 92.0 + 16.0;
    let top = y + (92.0 - lh(38.0) - lh(19.0)) / 2.0;
    widgets::text_fit(ui, tx, top, lh(38.0), name, name_style, color, tw);
    widgets::text_fit(ui, tx, top + lh(38.0), lh(19.0), &sub, sub_style, t.ink_3, tw);
}

// ---- Gallery: recent finished prints one at a time, their picture on one side and what they were on the other ----

/// The print the Gallery shows at `now`, if it has any.
pub fn slide_at(s: &State, now: f64) -> Option<&GalleryItem> {
    let items = &s.saver.gallery;
    let slide = (now / SLIDE).floor() as u64;
    items.get((slide % items.len().max(1) as u64) as usize)
}

/// The print the Gallery shows after the one it shows at `now`.
pub fn next_slide(s: &State, now: f64) -> Option<&GalleryItem> {
    slide_at(s, now + SLIDE)
}

fn gallery<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State) {
    let items = &s.saver.gallery;
    if items.is_empty() {
        return;
    }
    let t = ui.theme;
    let slide = (s.now / SLIDE).floor() as u64;
    let item: &GalleryItem = &items[(slide % items.len() as u64) as usize];
    // Each print takes the other side from the last, a little higher or lower, and the whole drifts.
    let right = slide % 2 == 1;
    let jitter = spread(slide);
    let (jx, jy) = ((jitter % 41) as f32 - 20.0, ((jitter >> 8) % 41) as f32 - 20.0);
    let (dx, dy) = drift(s.now, 16.0, 14.0);
    let (ox, oy) = (jx + dx, jy + dy);

    let picture = s.saver.pictures.get(&item.filename);
    let (pw, ph) = picture.map_or((300.0, 300.0), |p| (p.width as f32, p.height as f32));
    let text_w = 280.0;
    let gap = 28.0;
    let total = pw + gap + text_w;
    let left = ((800.0 - total) / 2.0).max(24.0) + ox;
    let (px, tx) = if right { (left + text_w + gap, left) } else { (left, left + pw + gap) };
    let py = ((480.0 - ph) / 2.0 + oy).round();
    match picture {
        Some(img) => {
            let clip = Rect::new(px.round(), py, pw, ph);
            let radius = if img.width == img.height { 0.0 } else { 14.0 };
            ui.push(Step::Image {
                image: img.clone(),
                x: px.round() as i32,
                y: py as i32,
                clip,
                radii: [radius; 4],
                opacity: 1.0,
            });
        }
        None => {
            let tile = Rect::new(px.round(), py, pw, ph);
            ui.push(Step::Box { r: tile, radius: 18.0, fill: t.surface, ring: None });
            let size = 96.0;
            let (ix, iy) = (tile.center_x() - size / 2.0, tile.center_y() - size / 2.0);
            ui.push(Step::Icon { icon: Icon::Box, x: ix, y: iy, size, color: t.ink_3 });
        }
    }

    // The words: when, what, the filament, how long and how much, then the line to the next print.
    let name = title(&item.filename);
    let name_style = TextStyle::new(30.0, BOLD);
    let name_lines = widgets::wrap(ui, &name, &name_style, text_w, 2);
    let block = lh(11.0) + 6.0 + name_lines.len() as f32 * lh(30.0) + 16.0 + lh(17.0) + 6.0 + lh(17.0);
    let mut y = ((480.0 - block) / 2.0 + oy).round();
    let when = match s.language() {
        crate::data::i18n::Language::Hungarian => {
            format!("Nyomtatva {}", format::ago(item.end_time, s.now, s.language()))
        }
        crate::data::i18n::Language::English => format!("Printed {}", format::ago(item.end_time, s.now, s.language())),
        crate::data::i18n::Language::Russian => {
            format!("Напечатано {}", format::ago(item.end_time, s.now, s.language()))
        }
        crate::data::i18n::Language::Chinese => {
            format!("{}打印", format::ago(item.end_time, s.now, s.language()))
        }
        crate::data::i18n::Language::Japanese => {
            format!("{}に印刷", format::ago(item.end_time, s.now, s.language()))
        }
    };
    widgets::section_label(ui, tx, y, &when);
    y += lh(11.0) + 6.0;
    for line in &name_lines {
        widgets::text(ui, tx, y, lh(30.0), line, name_style, t.ink);
        y += lh(30.0);
    }
    y += 16.0;
    let body = TextStyle::new(17.0, REGULAR);
    let mut fx = tx;
    if let Some(c) = item.color {
        ui.push(Step::Circle {
            cx: tx + 7.0,
            cy: y + lh(17.0) / 2.0,
            r: 7.0,
            fill: Some(c),
            stroke: Some((Color::WHITE.with_alpha(0.25), 1.0, None)),
        });
        fx += 24.0;
    }
    if let Some(f) = &item.filament {
        widgets::text_fit(ui, fx, y, lh(17.0), f, body, t.ink_2, text_w - (fx - tx));
    }
    y += lh(17.0) + 6.0;
    let mut facts = vec![format::duration(item.print_duration, s.language())];
    if let Some(g) = item.weight {
        facts.push(format::weight(g, s.language()));
    }
    widgets::text(ui, tx, y, lh(17.0), &facts.join(" · "), body, t.ink_2);

    let count = match s.language() {
        crate::data::i18n::Language::Hungarian => format!("{} / {}", (slide % items.len() as u64) + 1, items.len()),
        crate::data::i18n::Language::English => format!("{} of {}", (slide % items.len() as u64) + 1, items.len()),
        crate::data::i18n::Language::Russian => format!("{} из {}", (slide % items.len() as u64) + 1, items.len()),
        crate::data::i18n::Language::Chinese => format!("{} / {}", (slide % items.len() as u64) + 1, items.len()),
        crate::data::i18n::Language::Japanese => format!("{} / {}", (slide % items.len() as u64) + 1, items.len()),
    };
    let cs = TextStyle::new(14.0, SEMIBOLD);
    let cw = ui.measure(&count, &cs);
    let line_y = (480.0 - 28.0 + oy.min(0.0)).round();
    let bar = Rect::new(tx, line_y, text_w - cw - 12.0, 3.0);
    ui.push(Step::Box { r: bar, radius: 1.5, fill: Color::WHITE.with_alpha(0.1).over(Color::BLACK), ring: None });
    let done = ((s.now.rem_euclid(SLIDE)).floor() / SLIDE) as f32;
    if done > 0.0 {
        ui.push(Step::Box {
            r: Rect::new(bar.x, bar.y, (bar.w * done).round(), 3.0),
            radius: 1.5,
            fill: t.accent,
            ring: None,
        });
    }
    widgets::text(ui, bar.right() + 12.0, line_y + 1.5 - lh(14.0) / 2.0, lh(14.0), &count, cs, t.ink_3);
}

/// A file's name as a title: "phone_stand_v3.gcode" reads "Phone stand v3".
fn title(filename: &str) -> String {
    let name = format::display_name(filename).replace('_', " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => name,
    }
}

// ---- Spools: the Box's spools in their colors with each Box's air, their hubs turning ------------------------------

/// A spool face-on: its flange, the filament wound on it, and a hub whose three holes turn with it. All but the holes
/// and the hub's centre are drawn once and kept ([`Step::ShelfSpool`]), since only the holes move between frames.
fn shelf_spool<A: Clone + PartialEq>(ui: &mut Ui<A>, cx: f32, cy: f32, r: f32, slot: &Slot, loaded: bool, turn: f32) {
    let t = ui.theme;
    ui.push(Step::ShelfSpool(ShelfSpool {
        cx: cx as i32,
        cy: cy as i32,
        r,
        color: slot.color,
        present: slot.present,
        loaded,
        accent: t.accent,
        ink_3: t.ink_3,
        background: Color::BLACK,
    }));
    // Three holes round the hub that turn with it.
    for k in 0..3 {
        let a = (turn + k as f32 * 120.0).to_radians();
        let (hx, hy) = (cx + a.cos() * r * 0.23, cy + a.sin() * r * 0.23);
        ui.push(Step::Circle { cx: hx, cy: hy, r: r * 0.075, fill: Some(Color::BLACK), stroke: None });
    }
    ui.push(Step::Circle {
        cx,
        cy,
        r: r * 0.08,
        fill: Some(Color::BLACK),
        stroke: Some((Color::hex(0x2f353e), 1.0, None)),
    });
}

fn spools<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State) {
    // Only the slots and climates show, which the Box state has without the rest of the Box model.
    let b = crate::data::qbox::derive(&s.printer);
    let n = b.box_count;
    if n == 0 {
        return;
    }
    let t = ui.theme;
    // Two Boxes at a time; with more, the next pair every swap.
    let pairs = n.div_ceil(2);
    let swap = (s.now / SWAP).floor() as u64;
    let first = ((swap as usize / 2) % pairs) * 2;
    let mut shown: Vec<usize> = (first + 1..=(first + 2).min(n)).collect();
    if swap % 2 == 1 {
        shown.reverse();
    }
    let rows = shown.len() as f32;
    let r = 52.0;
    let row_h = 26.0 + (r + 6.0) * 2.0 + 8.0 + lh(16.0);
    let room_y = (480.0 - 24.0 * 2.0 - rows * row_h) / (rows + 1.0);
    let (dx, dy) = drift(s.now, 28.0, (room_y / 2.0).min(60.0));
    // Wrapped before it becomes an f32, which can't place a window's corners apart at billions of degrees.
    let turn = ((s.now * SPOOL_FPS).floor() / SPOOL_FPS * HUB_TURN).rem_euclid(360.0) as f32;
    let left = 32.0 + 28.0 + dx;
    let width = 800.0 - 64.0 - 56.0;
    for (k, unit) in shown.iter().enumerate() {
        let top = (24.0 + room_y + k as f32 * (row_h + room_y) + dy).round();
        let label = format!("Box {unit}");
        let lw = widgets::section_label(ui, left, top, &label);
        let air = b.climates.iter().find(|c| c.number == *unit);
        let mut right = left + width;
        if let Some(c) = air {
            let text = match (c.humidity, c.temperature) {
                (Some(h), Some(tc)) => format!("{h:.0}% · {tc:.0} °C"),
                (Some(h), None) => format!("{h:.0}%"),
                (None, Some(tc)) => format!("{tc:.0} °C"),
                (None, None) => String::new(),
            };
            if !text.is_empty() {
                let x =
                    widgets::text_right(ui, right, top - 2.0, lh(14.0), &text, TextStyle::new(14.0, REGULAR), t.ink_3);
                ui.push(Step::Icon {
                    icon: Icon::Droplets,
                    x: x - 20.0,
                    y: top - 2.0 + (lh(14.0) - 14.0) / 2.0,
                    size: 14.0,
                    color: t.ink_3,
                });
                right = x - 20.0 - 12.0;
            }
        }
        let line_y = top + lh(11.0) / 2.0;
        let line = Rect::new(left + lw + 12.0, line_y, (right - (left + lw + 12.0)).max(0.0), 1.0);
        ui.push(Step::Box { r: line, radius: 0.0, fill: Color::WHITE.with_alpha(0.08).over(Color::BLACK), ring: None });

        let cell = width / 4.0;
        for i in 0..4 {
            let index = (unit - 1) * 4 + i;
            let Some(slot) = b.slots.iter().find(|sl| sl.index == index) else { continue };
            let cx = (left + cell * (i as f32 + 0.5)).round();
            let cy = top + 26.0 + r + 6.0;
            let loaded = b.loaded == Some(index);
            shelf_spool(ui, cx, cy, r, slot, loaded, (turn + index as f32 * 37.0) % 360.0);
            // "1B PLA QIDI", centred under it.
            let kind =
                if slot.present { slot.kind.clone().unwrap_or_else(|| "—".into()) } else { ui.tr("Empty").into() };
            let brand = if slot.present { slot.vendor.clone().unwrap_or_default() } else { String::new() };
            let (ls, ks, bs) = (TextStyle::new(13.0, BOLD), TextStyle::new(16.0, BOLD), TextStyle::new(14.0, REGULAR));
            let (lw2, kw) = (ui.measure(&slot.label, &ls), ui.measure(&kind, &ks));
            let bw = if brand.is_empty() { 0.0 } else { 8.0 + ui.measure(&brand, &bs) };
            let w = (lw2 + 8.0 + kw + bw).min(cell - 8.0);
            let mut x = cx - w / 2.0;
            let ty = cy + r + 8.0;
            let base = ty + lh(16.0) * 0.75;
            let kind_color = if slot.present { t.ink } else { t.ink_3 };
            x += widgets::text_runs(ui, x, base, &[(&slot.label, ls, t.ink_3, 0.0), (&kind, ks, kind_color, 8.0)]);
            if !brand.is_empty() {
                let fitted = ui.fit(&brand, &bs, (cx + w / 2.0 - x - 8.0).max(0.0));
                widgets::text_runs(ui, x, base, &[(&fitted, bs, t.ink_2, 8.0)]);
            }
        }
    }
}

// ---- Stats: the printer's history in big numbers, and this week's hours ---------------------------------------------

/// Kilometres or metres of filament, from millimetres.
fn length(mm: f64) -> (String, &'static str) {
    let m = mm / 1000.0;
    if m >= 1000.0 {
        (format!("{:.1}", m / 1000.0), "km")
    } else {
        (format!("{m:.0}"), "m")
    }
}

/// A count with thousands separated: 1,284.
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn stats<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State) {
    let Some(totals) = s.saver.totals else { return };
    let t = ui.theme;
    let swap = (s.now / SWAP).floor() as u64;
    // Numbers above the week, then the week above them, each time with the numbers in the next order.
    let numbers_first = swap.is_multiple_of(2);
    let (km, unit) = length(totals.filament);
    let language = s.language();
    let mut big = [
        (
            grouped((totals.print_time / 3600.0).round() as u64),
            language.select("h", "ч"),
            language.select("printed", "печати"),
        ),
        (km, language.select(unit, if unit == "km" { "км" } else { "м" }), language.select("of filament", "филамента")),
        (grouped(totals.jobs), "", language.select("prints", "заданий")),
    ];
    big.rotate_left((swap % 3) as usize);

    let head_h = lh(11.0);
    let nums_h = 66.0 + 8.0 + lh(16.0);
    let week_h = 84.0;
    let block = head_h + 40.0 + nums_h + 56.0 + week_h;
    let (dx, dy) = drift(s.now, 40.0, ((480.0 - block) / 2.0 - 16.0).max(0.0));
    let top = ((480.0 - block) / 2.0 + dy).round();

    let mut head = s.identity.title().to_string();
    if let Some(since) = s.saver.since {
        head = match language {
            crate::data::i18n::Language::Hungarian => format!("{head} · {} óta", saver::month_year(since, language)),
            crate::data::i18n::Language::English => format!("{head} · since {}", saver::month_year(since, language)),
            crate::data::i18n::Language::Russian => format!("{head} · с {}", saver::month_year(since, language)),
            crate::data::i18n::Language::Chinese => format!("{head} · 自 {}", saver::month_year(since, language)),
            crate::data::i18n::Language::Japanese => format!("{head} · {} から", saver::month_year(since, language)),
        };
    }
    let hw = ui.measure(&head.to_uppercase(), &widgets::SECTION_LABEL);
    widgets::section_label(ui, 400.0 - hw / 2.0 + dx, top, &head);

    let (nums_top, week_top) = if numbers_first {
        (top + head_h + 40.0, top + head_h + 40.0 + nums_h + 56.0)
    } else {
        (top + head_h + 40.0 + week_h + 56.0, top + head_h + 40.0)
    };
    let col = (800.0 - 48.0 - 80.0) / 3.0;
    for (k, (value, unit, what)) in big.iter().enumerate() {
        let cx = 24.0 + 40.0 + col * (k as f32 + 0.5) + dx;
        let vs = TextStyle::new(66.0, BOLD).tracking(-0.02);
        let us = TextStyle::new(24.0, SEMIBOLD);
        let vw = ui.measure(value, &vs);
        let uw = if unit.is_empty() { 0.0 } else { 4.0 + ui.measure(unit, &us) };
        let x = cx - (vw + uw) / 2.0;
        let base = nums_top + 66.0 * 0.8;
        widgets::text_runs(ui, x, base, &[(value, vs, t.ink, 0.0), (unit, us, t.accent, 4.0)]);
        let ws = TextStyle::new(16.0, SEMIBOLD);
        let ww = ui.measure(what, &ws);
        widgets::text(ui, cx - ww / 2.0, nums_top + 66.0 + 8.0, lh(16.0), what, ws, t.ink_3);
    }

    let Some(week) = s.saver.week else { return };
    let max = week.iter().cloned().fold(0.0, f64::max).max(1.0);
    let bars_w = 360.0;
    let side_w = 150.0;
    let left = 400.0 - (bars_w + 16.0 + side_w) / 2.0 + dx;
    let bw = (bars_w - 6.0 * 10.0) / 7.0;
    let today = saver::local_day(s.now);
    for (i, secs) in week.iter().enumerate() {
        let x = left + i as f32 * (bw + 10.0);
        let h = ((secs / max) * 62.0).max(3.0) as f32;
        let is_today = i == 6;
        let fill = if is_today { t.accent } else { Color::WHITE.with_alpha(0.16).over(Color::BLACK) };
        let bar_bottom = week_top + 62.0;
        ui.push(Step::Box { r: Rect::new(x, bar_bottom - h, bw, h), radius: 5.0, fill, ring: None });
        let letter = saver::weekday_letter(today - (6 - i as i64), language);
        let ls = TextStyle::new(12.0, SEMIBOLD);
        let lw = ui.measure(letter, &ls);
        let lc = if is_today { t.accent_ink } else { t.ink_3 };
        widgets::text(ui, x + bw / 2.0 - lw / 2.0, bar_bottom + 6.0, lh(12.0), letter, ls, lc);
    }
    let hours = week.iter().sum::<f64>() / 3600.0;
    let sx = left + bars_w + 16.0;
    let hour_unit = language.select("h", "ч");
    let hs = if hours >= 10.0 { format!("{hours:.0} {hour_unit}") } else { format!("{hours:.1} {hour_unit}") };
    widgets::text(ui, sx, week_top + 18.0, lh(26.0), &hs, TextStyle::new(26.0, BOLD), t.ink);
    widgets::text(
        ui,
        sx,
        week_top + 18.0 + lh(26.0),
        lh(14.0),
        ui.tr("this week"),
        TextStyle::new(14.0, REGULAR),
        t.ink_3,
    );
}

// ---- Rain: lines of the last print's G-code written down columns by a falling head, then fading -----------------

fn rain<A: Clone + PartialEq>(ui: &mut Ui<A>, s: &State) {
    let Some(rain) = &s.saver.rain else { return };
    let t = ui.theme;
    let lines = &rain.lines;
    let tick = (s.now * RAIN_FPS).floor() as i64;
    let rows = (480.0 / RAIN_STEP).ceil() as i64;
    let style = TextStyle::new(12.0, 500);
    let head_style = TextStyle::new(12.0, BOLD);
    let head_color = Color::hex(0xfff6e6);
    // Four columns, each running two streams half a cycle apart, so every column always has one falling. A column's
    // two streams share its cycle and are each at most half of it long, so they never overlap.
    for stream in 0..8i64 {
        let lane = stream % 4;
        let lane_seed = spread(lane as u64 * 104_729 + 3);
        let cycle_len = rows + 20 + (lane_seed % 9) as i64;
        let seed = spread(stream as u64 * 7919 + 17);
        let len = 6 + (seed % (cycle_len / 2 - 8) as u64) as i64;
        let half = if stream >= 4 { cycle_len / 2 } else { 0 };
        let at = tick + ((lane_seed >> 16) % cycle_len as u64) as i64 + half;
        let cycle = at.div_euclid(cycle_len);
        let head = at.rem_euclid(cycle_len);
        // Every new stream starts a little left or right, so the columns' edges move too.
        let jitter = (spread(((cycle as u64) << 4) | stream as u64) % 21) as f32 - 10.0;
        let x = 16.0 + lane as f32 * 194.0 + jitter + 10.0;
        let first = (spread(cycle as u64 * 31 + stream as u64) % lines.len() as u64) as usize;
        for j in 0..len {
            let row = head - j;
            if !(0..rows).contains(&row) {
                continue;
            }
            // A line stays on its row once the head writes it, and only fades, as rain on a terminal does, so a frame
            // changes only the head and the lines crossing a step of the fade.
            let line = &lines[(first + row as usize) % lines.len()];
            let y = row as f32 * RAIN_STEP;
            // The newest line bright, the two after it near full, the body at half, and the last two dim. Steps
            // rather than a smooth fade, so a frame redraws only the lines that cross a step, not every line.
            if j == 0 {
                widgets::text(ui, x, y, RAIN_STEP, line, head_style, head_color);
            } else {
                let a = if j <= 2 {
                    0.85
                } else if j >= len - 2 {
                    0.16
                } else {
                    0.45
                };
                widgets::text(ui, x, y, RAIN_STEP, line, style, t.accent.with_alpha(a).over(Color::BLACK));
            }
        }
    }
    // The file and the time, on a dark backing, in a corner that changes every few minutes.
    let name = format::display_name(&rain.file);
    let (ns, cs) = (TextStyle::new(13.0, REGULAR), TextStyle::new(15.0, SEMIBOLD));
    let clock = format::clock(s.now, s.twelve_hour, s.language());
    let name = ui.fit(&name, &ns, 260.0);
    let w = 8.0 + ui.measure(&name, &ns) + 12.0 + ui.measure(&clock, &cs) + 8.0;
    let h = lh(15.0) + 8.0;
    let corner = (s.now / CORNER).floor() as i64 % 4;
    let (x, y) = match corner {
        0 => (800.0 - 20.0 - w, 480.0 - 16.0 - h),
        1 => (20.0, 480.0 - 16.0 - h),
        2 => (20.0, 16.0),
        _ => (800.0 - 20.0 - w, 16.0),
    };
    let backing = Rect::new(x, y, w, h);
    ui.push(Step::Box { r: backing.inset(-6.0), radius: 10.0, fill: Color::BLACK, ring: None });
    let base = y + 4.0 + lh(15.0) * 0.78;
    widgets::text_runs(ui, x + 8.0, base, &[(&name, ns, t.ink_3, 0.0), (&clock, cs, t.ink_2, 12.0)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_fixture_shows_its_own_screensaver() {
        // A saver with nothing to show falls back to Clock, so a fixture whose data doesn't parse would pass as Clock.
        for (name, saver) in [
            ("saver-stats", Saver::Stats),
            ("saver-logo", Saver::Logo),
            ("saver-spools", Saver::Spools),
            ("saver-gallery", Saver::Gallery),
            ("saver-rain", Saver::Rain),
            ("saver-image", Saver::Image),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}.json"));
            let (s, _) = crate::fixture::load(&path).unwrap();
            assert_eq!(shown(&s), saver, "{name}");
        }
    }

    #[test]
    fn image_stands_still_and_shows_the_clock_without_a_picture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/saver-image.json");
        let (mut s, _) = crate::fixture::load(&path).unwrap();
        assert_eq!(interval(Saver::Image), None, "it never steps");
        let look = Look::new(&s.identity);
        let k = key(&s, &look);
        s.now += 30.0;
        assert_eq!(key(&s, &look), k, "the same frame through the minute");
        // A picture that didn't decode, and no picture, show the clock.
        let stamp = s.saver.image_file.unwrap();
        s.saver.image = Some((stamp, None));
        assert_eq!(shown(&s), Saver::Clock);
        s.saver.image = None;
        assert_eq!(shown(&s), Saver::Image, "black while it's read");
        s.saver.image_file = None;
        assert_eq!(shown(&s), Saver::Clock);
    }

    #[test]
    fn drift_crosses_its_room_and_moves_once_a_minute() {
        let start = 1_796_589_120.0;
        assert_eq!(drift(start, 100.0, 50.0), drift(start + 59.0, 100.0, 50.0));
        let mut xs = std::collections::HashSet::new();
        let mut ys = std::collections::HashSet::new();
        for minute in 0..(47 * 29) {
            let (x, y) = drift(start + minute as f64 * 60.0, 100.0, 50.0);
            assert!(x.abs() <= 100.0 && y.abs() <= 50.0);
            xs.insert(x as i32);
            ys.insert(y as i32);
        }
        // It reaches within a step of both ends of its room on each axis (a step is 4/47 and 4/29 of the room), and
        // visits every pair of its x and y places, so its path covers the box.
        assert!(*xs.iter().max().unwrap() >= 91 && *xs.iter().min().unwrap() <= -91, "{xs:?}");
        assert!(*ys.iter().max().unwrap() >= 43 && *ys.iter().min().unwrap() <= -43, "{ys:?}");
        let pairs: std::collections::HashSet<(i32, i32)> = (0..(47 * 29))
            .map(|m| drift(start + m as f64 * 60.0, 100.0, 50.0))
            .map(|(x, y)| (x as i32, y as i32))
            .collect();
        assert_eq!(pairs.len(), xs.len() * ys.len());
    }

    #[test]
    fn numbers_read_as_the_mockup_writes_them() {
        assert_eq!(grouped(1284), "1,284");
        assert_eq!(grouped(612), "612");
        assert_eq!(length(8.2e6), ("8.2".to_string(), "km"));
        assert_eq!(length(640_000.0), ("640".to_string(), "m"));
    }
}
