//! Recording a frame ([`Ui`]) and putting it on a panel ([`Renderer`]).
//!
//! A screen is a function that records its steps and touch targets into a [`Ui`]. The renderer compares the steps
//! with the last frame's, redraws only the areas that changed into a scratch buffer, and writes those to the panel.

use super::damage::damage_with;
use super::step::{Item, Step};
use crate::data::i18n::Language;
use crate::gfx::canvas::Canvas;
use crate::gfx::color::{Color, Theme};
use crate::gfx::geom::{IRect, Rect, Scale};
use crate::gfx::hash::FxHashMap;
use crate::gfx::icons::Icons;
use crate::gfx::image::Image;
use crate::gfx::text::{Fonts, TextStyle};
use std::rc::Rc;
use std::time::Instant;

/// Pixels drawn at a time: 32 KB, the size of a Cortex-A35 core's data cache. On a Plus 5 a whole Files or Home frame
/// drew about a tenth faster than with 128 KB bands, and faster than with smaller or larger ones.
pub const BAND_PIXELS: i32 = 8 * 1024;

/// The upright screen every layout uses; panels turn it as they need.
pub const SCREEN: IRect = IRect::new(0, 0, 800, 480);

/// Where finished pixels go: a framebuffer, or memory for tests and previews.
pub trait Panel {
    /// Writes `bgra` (premultiplied, opaque, `region.w * region.h` pixels of blue, green, red, alpha bytes) to
    /// `region` of the upright screen.
    fn write(&mut self, region: IRect, bgra: &[u8]);

    /// Puts what was written on the display, once the first frame is in. Err with why it couldn't.
    fn show(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// A frame being recorded: drawing steps in paint order and touch targets, topmost last.
pub struct Ui<'a, A> {
    pub fonts: &'a Fonts,
    pub theme: &'a Theme,
    /// The target under a finger that is down now, drawn pressed.
    pub pressed: Option<A>,
    language: Language,
    items: Vec<Item>,
    hits: Vec<(Rect, A)>,
}

impl<'a, A: Clone + PartialEq> Ui<'a, A> {
    /// A frame whose lists allocate nothing until something is recorded, so one made only to measure costs nothing.
    pub fn new(fonts: &'a Fonts, theme: &'a Theme, pressed: Option<A>) -> Ui<'a, A> {
        Ui { fonts, theme, pressed, language: Language::English, items: Vec::new(), hits: Vec::new() }
    }

    /// A frame recorded into the lists of `spare`, a frame finished with, so their room is reused.
    pub fn reusing(fonts: &'a Fonts, theme: &'a Theme, pressed: Option<A>, spare: Frame<A>) -> Ui<'a, A> {
        let Frame { mut items, mut hits } = spare;
        items.clear();
        hits.clear();
        Ui { fonts, theme, pressed, language: Language::English, items, hits }
    }

    pub fn language(mut self, language: Language) -> Ui<'a, A> {
        self.language = language;
        self.fonts.prefer_japanese(language == Language::Japanese);
        self
    }

    /// Localize a Valve Oil-owned literal at the producer. Raw printer and
    /// operator text must go straight to the drawing primitives.
    pub fn tr(&self, text: &'static str) -> &'static str {
        crate::data::i18n::text(self.language, text)
    }

    pub fn locale(&self) -> Language {
        self.language
    }

    /// Adds a drawing step on top of what's recorded.
    pub fn push(&mut self, step: Step) {
        self.items.push(Item::new(step, self.fonts));
    }

    /// Adds a line of text that was just measured: `width` is `self.measure(&text, &style)`.
    pub fn push_text(&mut self, x: f32, baseline: f32, text: String, style: TextStyle, color: Color, width: f32) {
        debug_assert_eq!(width.to_bits(), self.measure(&text, &style).to_bits(), "{text:?} measured otherwise");
        let ink = self.fonts.ink(&text, &style);
        self.items.push(Item::text(x, baseline, text, style, color, width, ink));
    }

    /// Adds a step recorded before, as a cached sparkline is.
    pub fn push_item(&mut self, item: Item) {
        self.items.push(item);
    }

    /// Makes `r` a touch target for `action`, above the targets recorded before it.
    pub fn hit(&mut self, r: Rect, action: A) {
        self.hits.push((r, action));
    }

    /// Where the recording is, to [`Ui::rewind`] to.
    pub fn mark(&self) -> (usize, usize) {
        (self.items.len(), self.hits.len())
    }

    /// Drops what was recorded after `mark`.
    pub fn rewind(&mut self, (items, hits): (usize, usize)) {
        self.items.truncate(items);
        self.hits.truncate(hits);
    }

    /// How many touch targets are recorded so far, to [`Ui::clip_hits`] the ones recorded after.
    pub fn hit_count(&self) -> usize {
        self.hits.len()
    }

    /// Cuts the touch targets recorded since the `from`th to `to`, dropping those wholly outside it: what scrolled
    /// out of view can't be tapped.
    pub fn clip_hits(&mut self, from: usize, to: Rect) {
        let mut i = from;
        while i < self.hits.len() {
            let r = self.hits[i].0;
            let (x, y) = (r.x.max(to.x), r.y.max(to.y));
            let (right, bottom) = (r.right().min(to.right()), r.bottom().min(to.bottom()));
            if right > x && bottom > y {
                self.hits[i].0 = Rect::new(x, y, right - x, bottom - y);
                i += 1;
            } else {
                self.hits.remove(i);
            }
        }
    }

    /// Keeps only the touch targets recorded since the `from`th whose action `keep` accepts.
    pub fn retain_hits(&mut self, from: usize, keep: impl Fn(&A) -> bool) {
        let mut i = 0;
        self.hits.retain(|(_, a)| {
            i += 1;
            i <= from || keep(a)
        });
    }

    /// Whether `action`'s target is held down now.
    pub fn is_pressed(&self, action: &A) -> bool {
        self.pressed.as_ref() == Some(action)
    }

    /// The text's width in `style`.
    pub fn measure(&self, text: &str, style: &TextStyle) -> f32 {
        self.fonts.measure(text, style)
    }

    /// The text cut with an ellipsis to fit `width`.
    pub fn fit(&self, text: &str, style: &TextStyle, width: f32) -> String {
        self.fonts.truncate(text, style, width)
    }

    pub fn finish(self) -> Frame<A> {
        Frame { items: self.items, hits: self.hits }
    }
}

/// A recorded frame.
pub struct Frame<A> {
    pub items: Vec<Item>,
    pub hits: Vec<(Rect, A)>,
}

impl<A: Clone> Frame<A> {
    /// The topmost target under (x, y).
    pub fn hit_at(&self, x: f32, y: f32) -> Option<A> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a.clone())
    }
}

/// What drawing one frame took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawStats {
    pub areas: usize,
    pub pixels: i64,
    pub micros: u64,
    /// Of `micros`, the time spent copying to the panel.
    pub panel_micros: u64,
    /// Of `micros`, the time spent comparing the frame with the last to find what changed.
    pub damage_micros: u64,
}

/// Draws frames onto a panel where they differ from the last one. On a panel other than 800x480, each frame's steps
/// are first turned into device pixels ([`Step::scaled`]) and the whole panel, margins included, is drawn.
pub struct Renderer {
    /// The last frame's steps as drawn, in device pixels.
    last: Vec<Item>,
    /// An emptied list for the next frame to record into ([`Renderer::spare`]).
    spare: Vec<Item>,
    scratch: Vec<u32>,
    /// The steps that touch the area being drawn, so each band looks only at those.
    shortlist: Vec<usize>,
    tallies: super::damage::Tallies,
    whole: bool,
    scale: Scale,
    /// On a scaled panel: the last frame's steps' hashes as recorded, each with its place in `last`, so a step that
    /// comes back unchanged isn't scaled and measured again.
    recorded: FxHashMap<u64, usize>,
    /// On a scaled panel: an emptied list for the next frame's steps in device pixels.
    spare_device: Vec<Item>,
    /// On a scaled panel: pictures resized for it, by picture id, width and height, while a frame shows them.
    pictures: FxHashMap<(u64, usize, usize), Rc<Image>>,
    pub fonts: Fonts,
    pub icons: Icons,
}

impl Default for Renderer {
    fn default() -> Self {
        Renderer::new()
    }
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer {
            last: Vec::new(),
            spare: Vec::new(),
            scratch: Vec::new(),
            shortlist: Vec::new(),
            tallies: super::damage::Tallies::default(),
            whole: true,
            scale: Scale::of_800x480(),
            recorded: FxHashMap::default(),
            spare_device: Vec::new(),
            pictures: FxHashMap::default(),
            fonts: Fonts::new(),
            icons: Icons::default(),
        }
    }

    /// A renderer for a panel the screen sits on at `scale`.
    pub fn with_scale(scale: Scale) -> Renderer {
        let mut r = Renderer::new();
        r.set_scale(scale);
        r
    }

    /// Draws on a panel the screen sits on at `scale` from now on; the next frame is drawn whole.
    pub fn set_scale(&mut self, scale: Scale) {
        self.scale = scale;
        self.whole = true;
        self.last.clear();
        self.recorded.clear();
        self.pictures.clear();
    }

    /// The emptied list of the frame before the last, for the next frame to record into ([`Ui::reusing`]).
    pub fn spare(&mut self) -> Vec<Item> {
        std::mem::take(&mut self.spare)
    }

    /// The next frame is drawn whole, as after the panel was drawn on by something else.
    pub fn invalidate(&mut self) {
        self.whole = true;
    }

    /// Draws `items` where they differ from the last frame, on a page of `background`.
    pub fn draw(&mut self, items: Vec<Item>, background: Color, panel: &mut dyn Panel) -> DrawStats {
        let started = Instant::now();
        // On a scaled panel the steps are drawn in device pixels, and the steps as recorded are kept beside them.
        let (items, recorded) =
            if self.scale == Scale::of_800x480() { (items, None) } else { (self.device(items.iter()), Some(items)) };
        let screen = self.scale.panel();
        let areas = if self.whole { vec![screen] } else { damage_with(&mut self.tallies, &self.last, &items, screen) };
        self.whole = false;
        let damage_micros = started.elapsed().as_micros() as u64;
        let mut stats = DrawStats { areas: areas.len(), damage_micros, ..DrawStats::default() };
        for area in &areas {
            stats.pixels += area.area();
            self.shortlist.clear();
            self.shortlist
                .extend(items.iter().enumerate().filter(|(_, item)| item.bounds.intersects(area)).map(|(i, _)| i));
            // A band of rows at a time, small enough to stay in the core's cache while it's drawn and copied out.
            let rows = (BAND_PIXELS / area.w.max(1)).max(1);
            let mut y = area.y;
            while y < area.bottom() {
                let band = IRect::new(area.x, y, area.w, rows.min(area.bottom() - y));
                y += band.h;
                let size = (band.w * band.h) as usize;
                if self.scratch.len() < size {
                    self.scratch.resize(size, 0);
                }
                let buf = &mut self.scratch[..size];
                {
                    let mut canvas = Canvas::new(buf, band, &self.fonts, &self.icons);
                    // Steps under one that paints the whole band in one opaque color can't show, nor can the page.
                    let list = &self.shortlist;
                    let first = list.iter().rposition(|&i| items[i].step.opaque_over(&band));
                    if first.is_none() {
                        canvas.clear(background);
                    }
                    for &i in &list[first.unwrap_or(0)..] {
                        if items[i].bounds.intersects(&band) {
                            items[i].step.draw(&mut canvas);
                        }
                    }
                }
                let copying = Instant::now();
                panel.write(band, bytemuck::cast_slice(buf));
                stats.panel_micros += copying.elapsed().as_micros() as u64;
            }
        }
        // The frame before keeps only its list's room: what its steps hold, such as pictures, goes now.
        self.spare = std::mem::replace(&mut self.last, items);
        self.spare.clear();
        if let Some(recorded) = recorded {
            self.keep_recorded(recorded);
        }
        stats.micros = started.elapsed().as_micros() as u64;
        stats
    }
}

impl Renderer {
    /// `items` in device pixels, each taken from the last frame when it was recorded the same.
    fn device<'i>(&mut self, items: impl Iterator<Item = &'i Item>) -> Vec<Item> {
        let Renderer { last, recorded, spare_device, pictures, scale, fonts, .. } = self;
        let mut resize = |image: &Rc<Image>, w: usize, h: usize| {
            pictures.entry((image.id, w, h)).or_insert_with(|| Rc::new(image.resized(w, h))).clone()
        };
        let mut device = std::mem::take(spare_device);
        device.extend(items.map(|item| match recorded.get(&item.hash) {
            Some(&i) => last[i].clone(),
            None => Item::new(item.step.scaled(scale, fonts, &mut resize), fonts),
        }));
        device
    }

    /// After a scaled frame is drawn: keeps its steps as recorded for the next frame to match, and lets go of the
    /// resized pictures it doesn't show, which only the cache holds now.
    fn keep_recorded(&mut self, mut recorded: Vec<Item>) {
        self.pictures.retain(|_, picture| Rc::strong_count(picture) > 1);
        self.recorded.clear();
        self.recorded.extend(recorded.iter().enumerate().map(|(i, item)| (item.hash, i)));
        recorded.clear();
        self.spare_device = std::mem::replace(&mut self.spare, recorded);
    }

    /// Draws `items` without showing them, so the glyphs and icons they use are ready before a tap needs them.
    pub fn warm(&mut self, items: &[Item], background: Color) {
        // On a scaled panel, in device pixels, leaving pictures out: resizing them is for the frame that shows them.
        let device = (self.scale != Scale::of_800x480())
            .then(|| self.device(items.iter().filter(|item| !matches!(item.step, Step::Image { .. }))));
        let items = device.as_deref().unwrap_or(items);
        let screen = self.scale.panel();
        // In the drawing's bands, so the scratch buffer stays a band's size rather than the screen's.
        let rows = (BAND_PIXELS / screen.w.max(1)).max(1);
        let mut y = screen.y;
        while y < screen.bottom() {
            let band = IRect::new(screen.x, y, screen.w, rows.min(screen.bottom() - y));
            y += band.h;
            let size = (band.w * band.h) as usize;
            if self.scratch.len() < size {
                self.scratch.resize(size, 0);
            }
            let mut canvas = Canvas::new(&mut self.scratch[..size], band, &self.fonts, &self.icons);
            canvas.clear(background);
            for item in items.iter().filter(|item| item.bounds.intersects(&band)) {
                item.step.draw(&mut canvas);
            }
        }
        if let Some(mut device) = device {
            device.clear();
            self.spare_device = device;
        }
    }
}

/// A panel in memory: the whole upright screen as B, G, R, A bytes, for tests and the headless renderer.
pub struct MemoryPanel {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
    /// Every region written, in order.
    pub writes: Vec<IRect>,
}

impl MemoryPanel {
    pub fn new(width: usize, height: usize) -> MemoryPanel {
        MemoryPanel { width, height, bgra: vec![0; width * height * 4], writes: Vec::new() }
    }

    /// The screen as a PNG.
    pub fn png(&self) -> Vec<u8> {
        let mut rgba = self.bgra.clone();
        rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().expect("png header");
            w.write_image_data(&rgba).expect("png data");
        }
        out
    }
}

impl Panel for MemoryPanel {
    fn write(&mut self, region: IRect, bgra: &[u8]) {
        self.writes.push(region);
        let row = region.w as usize * 4;
        for y in 0..region.h as usize {
            let dst = ((region.y as usize + y) * self.width + region.x as usize) * 4;
            self.bgra[dst..dst + row].copy_from_slice(&bgra[y * row..(y + 1) * row]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::step::Ring;

    fn frame(fonts: &Fonts, temp: &str) -> Vec<Item> {
        let theme = Theme::dark(None);
        let mut ui: Ui<()> = Ui::new(fonts, &theme, None);
        ui.push(Step::Box {
            r: Rect::new(100.0, 62.0, 218.0, 112.0),
            radius: 14.0,
            fill: theme.surface,
            ring: Some(Ring::outset(theme.line, 1.0)),
        });
        ui.push(Step::Text {
            x: 114.0,
            baseline: 131.0,
            text: temp.into(),
            style: TextStyle::new(30.0, 700),
            color: theme.ink,
        });
        ui.finish().items
    }

    /// Drawing only what changed leaves the panel as drawing the whole frame does.
    #[test]
    fn partial_frames_match_whole_frames() {
        let fonts = Fonts::new();
        let bg = Theme::dark(None).page;
        let mut partial = Renderer::new();
        let mut panel = MemoryPanel::new(800, 480);
        partial.draw(frame(&fonts, "41°"), bg, &mut panel);
        let stats = partial.draw(frame(&fonts, "42°"), bg, &mut panel);
        assert_eq!(stats.areas, 1);
        assert!(stats.pixels < 60 * 60, "{stats:?}");
        let unchanged = partial.draw(frame(&fonts, "42°"), bg, &mut panel);
        assert_eq!(unchanged.areas, 0);

        let mut whole = Renderer::new();
        let mut reference = MemoryPanel::new(800, 480);
        whole.draw(frame(&fonts, "42°"), bg, &mut reference);
        assert!(panel.bgra == reference.bgra, "partial redraw differs from a whole redraw");
    }

    /// On a small panel, a frame lands inside the margins, a change redraws a part a scale squared the size, and
    /// drawing it in part gives the pixels drawing it whole does.
    #[test]
    fn small_panels_draw_the_screen_scaled() {
        let fonts = Fonts::new();
        let bg = Theme::dark(None).page;
        let scale = Scale::of_480x272();
        let mut partial = Renderer::with_scale(scale);
        let mut panel = MemoryPanel::new(480, 272);
        let first = partial.draw(frame(&fonts, "41°"), bg, &mut panel);
        assert_eq!(first.pixels, 480 * 272);
        let stats = partial.draw(frame(&fonts, "42°"), bg, &mut panel);
        assert_eq!(stats.areas, 1);
        assert!(stats.pixels < 34 * 34, "{stats:?}");
        assert_eq!(partial.draw(frame(&fonts, "42°"), bg, &mut panel).areas, 0);

        let mut whole = Renderer::with_scale(scale);
        let mut reference = MemoryPanel::new(480, 272);
        whole.draw(frame(&fonts, "42°"), bg, &mut reference);
        assert!(panel.bgra == reference.bgra, "partial redraw differs from a whole redraw");
        // The box's top-left corner at (100, 62) is at (71.25, 35.875); left of it is the page.
        let px = |x: usize, y: usize| &reference.bgra[(y * 480 + x) * 4..][..3];
        assert_eq!(px(60, 60), [bg.b, bg.g, bg.r]);
        assert_ne!(px(100, 60), [bg.b, bg.g, bg.r]);
    }

    /// The renderer keeps a resized copy of each picture the frame shows, and only those.
    #[test]
    fn resized_pictures_are_kept_while_shown() {
        let fonts = Fonts::new();
        let theme = Theme::dark(None);
        let picture = |id: u64| {
            let image = Rc::new(Image::new(id, 32, 32, vec![255; 32 * 32 * 4]));
            Step::Image { image, x: 10, y: 10, clip: Rect::new(10.0, 10.0, 32.0, 32.0), radii: [0.0; 4], opacity: 1.0 }
        };
        let frame = |ids: &[u64]| {
            let mut ui: Ui<()> = Ui::new(&fonts, &theme, None);
            ids.iter().for_each(|id| ui.push(picture(*id)));
            ui.finish().items
        };
        let mut r = Renderer::with_scale(Scale::of_480x272());
        let mut panel = MemoryPanel::new(480, 272);
        // Warming a frame doesn't resize its pictures.
        r.warm(&frame(&[1, 2]), theme.page);
        assert!(r.pictures.is_empty());
        r.draw(frame(&[1, 2]), theme.page, &mut panel);
        assert_eq!(r.pictures.len(), 2);
        let kept: Vec<Rc<Image>> = r.pictures.values().cloned().collect();
        // Drawn again, the frame's steps are reused with the pictures they hold, and the cache keeps the same ones.
        r.draw(frame(&[1, 2]), theme.page, &mut panel);
        assert_eq!(r.pictures.len(), 2);
        assert!(kept.iter().all(|p| r.pictures.values().any(|q| Rc::ptr_eq(p, q))));
        let Step::Image { image, .. } = &r.last[0].step else { panic!() };
        assert!(kept.iter().any(|p| Rc::ptr_eq(p, image)));
        drop(kept);
        r.draw(frame(&[1, 2]), theme.page, &mut panel);
        assert_eq!(r.pictures.len(), 2, "the reused steps' pictures count as shown");
        r.draw(frame(&[2]), theme.page, &mut panel);
        assert_eq!(r.pictures.keys().map(|k| k.0).collect::<Vec<_>>(), [2]);
        let spare = r.spare();
        assert!(spare.is_empty() && spare.capacity() >= 2, "the frame before's list comes back for reuse");
    }

    #[test]
    fn topmost_target_wins() {
        let fonts = Fonts::new();
        let theme = Theme::dark(None);
        let mut ui: Ui<u8> = Ui::new(&fonts, &theme, None);
        ui.hit(Rect::new(0.0, 0.0, 100.0, 100.0), 1);
        ui.hit(Rect::new(50.0, 50.0, 10.0, 10.0), 2);
        let f = ui.finish();
        assert_eq!(f.hit_at(55.0, 55.0), Some(2));
        assert_eq!(f.hit_at(10.0, 10.0), Some(1));
        assert_eq!(f.hit_at(200.0, 10.0), None);
    }
}
