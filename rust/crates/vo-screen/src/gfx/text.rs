//! Montserrat, VO UI's typeface, shaped with its kerning and tabular figures (VO UI sets `tabular-nums` on the whole
//! page) and drawn anti-aliased. The variable font is built into the program; each weight is an instance of it.
//! A Noto Sans SC subset gives Chinese text its glyphs. Each character is drawn in Montserrat when Montserrat has it
//! and in Noto otherwise, as a browser falls back from one font to the next, so a line is shaped in runs of one font.
//! While the screen is in Japanese, an M PLUS 1 subset comes between them, so Japanese text has Japanese glyph forms.
//!
//! Text is positioned as CSS positions a line: [`baseline`] gives the baseline of a line box of a given height.

use crate::gfx::hash::{hash_of, FxHashMap};
use ab_glyph_rasterizer::{point, Point, Rasterizer};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder, Tag};
use rustybuzz::{script, Direction, Face, Feature, ShapePlan, UnicodeBuffer, Variation};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

static MONTSERRAT: &[u8] = include_bytes!("../../../../../scripts/fonts/Montserrat-VF.ttf");
static NOTO_SANS_SC: &[u8] = include_bytes!("../../../../../scripts/fonts/NotoSansSC-VF.ttf");
static MPLUS1: &[u8] = include_bytes!("../../../../../scripts/fonts/MPLUS1-VF.ttf");
const UNITS_PER_EM: f32 = 1000.0;

/// Which embedded face shapes a run of text, and so a glyph's font, part of its cache keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FontId {
    Montserrat,
    Noto,
    Mplus,
}
/// Montserrat's ascender and descender (hhea and typo, which it uses for line boxes), in em.
pub const ASCENT: f32 = 0.968;
pub const DESCENT: f32 = 0.251;
/// CSS `line-height: normal` for Montserrat, in em.
pub const LINE_NORMAL: f32 = ASCENT + DESCENT;
/// Glyph positions are kept to a quarter pixel across.
const SUBPIXEL: f32 = 4.0;
/// Shaped lines and glyph bitmaps kept in each of a cache's two generations ([`Gens`]). Every test fixture's screen
/// drawn after the start-up warm-up shapes about 950 lines and rasterizes about 2,500 glyphs, more than a printer
/// shows, so a generation holds what the warm-up drew until it's used. At most about 0.8 MB of lines and 2.3 MB of
/// glyphs, which fill far more slowly.
const LINES_KEPT: usize = 1500;
const GLYPHS_KEPT: usize = 3000;

/// A text style: size in CSS pixels, CSS font weight, and letter-spacing in em.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub tracking: f32,
}

impl TextStyle {
    pub const fn new(size: f32, weight: u16) -> TextStyle {
        TextStyle { size, weight, tracking: 0.0 }
    }

    pub const fn tracking(self, em: f32) -> TextStyle {
        TextStyle { tracking: em, ..self }
    }

    /// A key that hashes: size in 1/64 px, weight, and tracking in 1/1000 em.
    pub fn key(&self) -> (u32, u16, i32) {
        ((self.size * 64.0).round() as u32, self.weight, (self.tracking * 1000.0).round() as i32)
    }
}

/// The baseline of text in `style` set in a line box `line_height` tall whose top is at `top`, as CSS places it.
pub fn baseline(top: f32, line_height: f32, size: f32) -> f32 {
    top + (line_height - LINE_NORMAL * size) / 2.0 + ASCENT * size
}

/// One glyph's coverage, placed relative to the pen position on the baseline (y grows down).
pub struct GlyphBitmap {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

/// A glyph to draw: its bitmap's top-left corner in pixels.
pub struct PlacedGlyph {
    pub x: i32,
    pub y: i32,
    pub bitmap: Rc<GlyphBitmap>,
}

/// Shaped glyphs of one line: each glyph's font and id with its pen position in pixels from the line's start, and how
/// far its glyphs' outlines reach above and below the baseline in pixels.
struct Shaped {
    glyphs: Vec<(FontId, u16, f32)>,
    width: f32,
    up: f32,
    down: f32,
}

type GlyphKey = (FontId, u16, u32, u16, u8);

/// A cache kept in two generations. A hit in the older one moves to the newer, and when the newer reaches its limit
/// it becomes the older and the older goes. What's been used since the last turn survives it, so a cache that fills
/// with a print's passing numbers drops them a generation at a time, never the lines on screen all at once, and holds
/// at most twice its limit.
struct Gens<K, V> {
    new: FxHashMap<K, V>,
    old: FxHashMap<K, V>,
    limit: usize,
}

impl<K: std::hash::Hash + Eq, V: Clone> Gens<K, V> {
    fn new(limit: usize) -> Gens<K, V> {
        Gens { new: FxHashMap::default(), old: FxHashMap::default(), limit }
    }

    fn get(&mut self, key: K) -> Result<V, K> {
        if let Some(v) = self.new.get(&key) {
            return Ok(v.clone());
        }
        match self.old.remove(&key) {
            Some(v) => {
                self.insert(key, v.clone());
                Ok(v)
            }
            None => Err(key),
        }
    }

    fn clear(&mut self) {
        self.new.clear();
        self.old.clear();
    }

    fn insert(&mut self, key: K, value: V) {
        if self.new.len() >= self.limit {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(key, value);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.new.len() + self.old.len()
    }
}

/// The typeface and its caches. One per thread that lays out or draws text.
pub struct Fonts {
    faces: RefCell<Vec<(FontId, u16, Rc<Face<'static>>)>>,
    glyphs: RefCell<Gens<GlyphKey, Rc<GlyphBitmap>>>,
    /// Shaped lines by the text's hash and the style's key.
    shaped: RefCell<Gens<(u64, (u32, u16, i32)), Rc<Shaped>>>,
    /// A shaping plan per (font, weight), made once.
    plans: RefCell<Vec<(FontId, u16, Rc<ShapePlan>)>>,
    /// How far each glyph's outline reaches above and below the baseline in font units, by font, weight and glyph, so
    /// a new line doesn't walk its glyphs' outlines again. At most the font's glyphs for each weight used.
    extents: RefCell<FxHashMap<(FontId, u16, u16), Option<(f32, f32)>>>,
    /// Lining figure glyph ids and their tabular forms, in case shaping leaves a lining figure.
    figures: Vec<(u16, u16)>,
    /// The font chosen for each character: Montserrat when it has the glyph, else Noto when that has it.
    covers: RefCell<FxHashMap<char, FontId>>,
    /// Whether M PLUS 1 comes before Noto, while the screen is in Japanese.
    japanese: Cell<bool>,
}

impl Default for Fonts {
    fn default() -> Self {
        Fonts::new()
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        let face = Face::from_slice(MONTSERRAT, 0).expect("Montserrat is a valid font");
        const DIGITS: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
        let figures = (0..10)
            .filter_map(|d| {
                let lining = face.glyph_index(char::from_digit(d, 10)?)?;
                let tabular = face.glyph_index_by_name(&format!("{}.tf", DIGITS[d as usize]))?;
                Some((lining.0, tabular.0))
            })
            .collect();
        Fonts {
            faces: RefCell::new(Vec::new()),
            glyphs: RefCell::new(Gens::new(GLYPHS_KEPT)),
            shaped: RefCell::new(Gens::new(LINES_KEPT)),
            plans: RefCell::new(Vec::new()),
            extents: RefCell::new(FxHashMap::default()),
            figures,
            covers: RefCell::new(FxHashMap::default()),
            japanese: Cell::new(false),
        }
    }

    /// Puts M PLUS 1 before Noto for Japanese, or takes it out. Lines shaped with the other order are shaped again.
    pub fn prefer_japanese(&self, on: bool) {
        if self.japanese.replace(on) != on {
            self.covers.borrow_mut().clear();
            self.shaped.borrow_mut().clear();
        }
    }

    fn data(font: FontId) -> &'static [u8] {
        match font {
            FontId::Montserrat => MONTSERRAT,
            FontId::Noto => NOTO_SANS_SC,
            FontId::Mplus => MPLUS1,
        }
    }

    fn face(&self, font: FontId, weight: u16) -> Rc<Face<'static>> {
        let mut faces = self.faces.borrow_mut();
        if let Some((_, _, face)) = faces.iter().find(|(f, w, _)| *f == font && *w == weight) {
            return face.clone();
        }
        let mut face = Face::from_slice(Self::data(font), 0).expect("a built-in font is valid");
        face.set_variations(&[Variation { tag: Tag::from_bytes(b"wght"), value: weight as f32 }]);
        let face = Rc::new(face);
        faces.push((font, weight, face.clone()));
        face
    }

    fn plan(&self, font: FontId, weight: u16, face: &Face<'static>) -> Rc<ShapePlan> {
        let mut plans = self.plans.borrow_mut();
        if let Some((_, _, plan)) = plans.iter().find(|(f, w, _)| *f == font && *w == weight) {
            return plan.clone();
        }
        let features = [Feature::new(Tag::from_bytes(b"tnum"), 1, ..), Feature::new(Tag::from_bytes(b"kern"), 1, ..)];
        let script = match font {
            FontId::Montserrat => script::LATIN,
            FontId::Noto | FontId::Mplus => script::HAN,
        };
        let plan = Rc::new(ShapePlan::new(face, Direction::LeftToRight, Some(script), None, &features));
        plans.push((font, weight, plan.clone()));
        plan
    }

    /// The font that shapes `ch`: Montserrat when it has the glyph, else Noto when that has it, else Montserrat's
    /// .notdef as before.
    fn font_for_char(&self, ch: char) -> FontId {
        let mut covers = self.covers.borrow_mut();
        if let Some(&font) = covers.get(&ch) {
            return font;
        }
        // Japanese text takes M PLUS 1 before Noto; other text takes it after, so a Japanese name such as the
        // language picker's 日本語 still has every glyph.
        let order = if self.japanese.get() {
            [FontId::Montserrat, FontId::Mplus, FontId::Noto]
        } else {
            [FontId::Montserrat, FontId::Noto, FontId::Mplus]
        };
        let font = order
            .into_iter()
            .find(|&font| self.face(font, 400).glyph_index(ch).is_some_and(|id| id.0 != 0))
            .unwrap_or(FontId::Montserrat);
        covers.insert(ch, font);
        font
    }

    /// A line shaped, from the cache when it was shaped before.
    fn shaped(&self, text: &str, style: &TextStyle) -> Rc<Shaped> {
        let key = match self.shaped.borrow_mut().get((hash_of(text), style.key())) {
            Ok(found) => return found,
            Err(key) => key,
        };
        let shaped = Rc::new(self.shape(text, style));
        self.shaped.borrow_mut().insert(key, shaped.clone());
        shaped
    }

    fn shape(&self, text: &str, style: &TextStyle) -> Shaped {
        let scale = style.size / UNITS_PER_EM;
        let spacing = style.tracking * style.size;
        let mut pen = 0.0;
        let (mut up, mut down) = (0.0f32, 0.0f32);
        let mut glyphs = Vec::with_capacity(text.len());
        let mut runs = text.char_indices().map(|(i, ch)| (i, self.font_for_char(ch))).peekable();
        while let Some((start, font)) = runs.next() {
            let mut end = text.len();
            while let Some(&(i, next)) = runs.peek() {
                if next != font {
                    end = i;
                    break;
                }
                runs.next();
            }
            let face = self.face(font, style.weight);
            let plan = self.plan(font, style.weight, &face);
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(&text[start..end]);
            buffer.set_direction(Direction::LeftToRight);
            buffer.set_script(match font {
                FontId::Montserrat => script::LATIN,
                FontId::Noto | FontId::Mplus => script::HAN,
            });
            let out = rustybuzz::shape_with_plan(&face, &plan, buffer);
            let mut extents = self.extents.borrow_mut();
            for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
                let mut id = info.glyph_id as u16;
                // Older shapers may leave lining digits; keep figures tabular whatever the font's GSUB does.
                if font == FontId::Montserrat {
                    if let Some(&(_, tabular)) = self.figures.iter().find(|(lining, _)| *lining == id) {
                        id = tabular;
                    }
                }
                let reach = *extents.entry((font, style.weight, id)).or_insert_with(|| {
                    let mut extent = Extent::default();
                    face.outline_glyph(GlyphId(id), &mut extent).map(|_| (extent.top, extent.bottom))
                });
                if let Some((top, bottom)) = reach {
                    up = up.max((top + pos.y_offset as f32) * scale);
                    down = down.max(-(bottom + pos.y_offset as f32) * scale);
                }
                glyphs.push((font, id, pen + pos.x_offset as f32 * scale));
                pen += pos.x_advance as f32 * scale + spacing;
            }
        }
        // CSS letter-spacing adds after every character, the last included.
        Shaped { glyphs, width: pen, up, down }
    }

    /// The advance width of `text` on one line.
    pub fn measure(&self, text: &str, style: &TextStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.shaped(text, style).width
    }

    /// How many glyphs `text` shapes to: tracking adds after each one.
    pub fn glyphs(&self, text: &str, style: &TextStyle) -> usize {
        self.shaped(text, style).glyphs.len()
    }

    /// `text` cut to fit `max_width` with an ellipsis at the end, as CSS's `truncate`; unchanged when it fits.
    pub fn truncate(&self, text: &str, style: &TextStyle, max_width: f32) -> String {
        if self.measure(text, style) <= max_width + 0.01 {
            return text.to_string();
        }
        // The byte offset after each character, so each candidate is a slice of `text` written into one buffer.
        let ends = |n: usize| if n == 0 { 0 } else { text.char_indices().nth(n).map_or(text.len(), |(i, _)| i) };
        let (mut lo, mut hi) = (0usize, text.chars().count());
        let mut candidate = String::with_capacity(text.len() + '…'.len_utf8());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            candidate.clear();
            candidate.push_str(&text[..ends(mid)]);
            candidate.push('…');
            if self.measure(&candidate, style) <= max_width + 0.01 {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        candidate.clear();
        candidate.push_str(text[..ends(lo)].trim_end());
        candidate.push('…');
        candidate
    }

    /// The pixels `text` itself covers above and below its baseline, from its glyphs' outlines with their control
    /// points, as [`Outline::rasterize`] bounds a glyph's bitmap. Digits don't reach as far as `Й` or `g`, so a
    /// line's redraw is no taller than what it draws.
    pub fn ink(&self, text: &str, style: &TextStyle) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let shaped = self.shaped(text, style);
        (shaped.up, shaped.down)
    }

    /// The glyphs of `text` with their bitmaps placed for a line starting at `x` on `baseline`, one at a time, so
    /// drawing a line in each band it crosses doesn't allocate a list of them.
    pub fn layout(
        &self,
        text: &str,
        style: &TextStyle,
        x: f32,
        baseline: f32,
    ) -> impl Iterator<Item = PlacedGlyph> + '_ {
        let shaped = self.shaped(text, style);
        let base = baseline.round() as i32;
        let style = *style;
        (0..shaped.glyphs.len()).filter_map(move |i| {
            let (font, id, dx) = shaped.glyphs[i];
            let pen = x + dx;
            let whole = pen.floor();
            let sub = ((pen - whole) * SUBPIXEL).round() as u8;
            let (whole, sub) = if sub as f32 >= SUBPIXEL { (whole + 1.0, 0) } else { (whole, sub) };
            let bitmap = self.glyph(font, id, &style, sub)?;
            Some(PlacedGlyph { x: whole as i32 + bitmap.left, y: base + bitmap.top, bitmap })
        })
    }

    fn glyph(&self, font: FontId, id: u16, style: &TextStyle, sub: u8) -> Option<Rc<GlyphBitmap>> {
        let key = match self.glyphs.borrow_mut().get((font, style.weight, (style.size * 64.0).round() as u32, id, sub))
        {
            Ok(found) => return Some(found),
            Err(key) => key,
        };
        let face = self.face(font, style.weight);
        let scale = style.size / UNITS_PER_EM;
        let mut outline = Outline {
            scale,
            dx: sub as f32 / SUBPIXEL,
            segments: Vec::new(),
            start: point(0.0, 0.0),
            last: point(0.0, 0.0),
        };
        face.outline_glyph(GlyphId(id), &mut outline)?;
        let bitmap = Rc::new(outline.rasterize());
        self.glyphs.borrow_mut().insert(key, bitmap.clone());
        Some(bitmap)
    }
}

/// The highest and lowest points of a glyph's outline, control points included, in font units with y up. Starts at
/// the baseline, so a glyph wholly above or below it still counts the baseline.
#[derive(Default)]
struct Extent {
    top: f32,
    bottom: f32,
}

impl Extent {
    fn see(&mut self, y: f32) {
        self.top = self.top.max(y);
        self.bottom = self.bottom.min(y);
    }
}

impl OutlineBuilder for Extent {
    fn move_to(&mut self, _x: f32, y: f32) {
        self.see(y);
    }

    fn line_to(&mut self, _x: f32, y: f32) {
        self.see(y);
    }

    fn quad_to(&mut self, _x1: f32, y1: f32, _x: f32, y: f32) {
        self.see(y1);
        self.see(y);
    }

    fn curve_to(&mut self, _x1: f32, y1: f32, _x2: f32, y2: f32, _x: f32, y: f32) {
        self.see(y1);
        self.see(y2);
        self.see(y);
    }

    fn close(&mut self) {}
}

enum Segment {
    Line(Point, Point),
    Quad(Point, Point, Point),
    Cubic(Point, Point, Point, Point),
}

/// A glyph outline in pixels, y down, collected so its bounds are known before it is rasterized.
struct Outline {
    scale: f32,
    dx: f32,
    segments: Vec<Segment>,
    start: Point,
    last: Point,
}

impl Outline {
    fn p(&self, x: f32, y: f32) -> Point {
        point(x * self.scale + self.dx, -y * self.scale)
    }

    fn rasterize(self) -> GlyphBitmap {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut see = |p: &Point| {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        };
        for s in &self.segments {
            match s {
                Segment::Line(a, b) => [a, b].into_iter().for_each(&mut see),
                Segment::Quad(a, b, c) => [a, b, c].into_iter().for_each(&mut see),
                Segment::Cubic(a, b, c, d) => [a, b, c, d].into_iter().for_each(&mut see),
            }
        }
        if self.segments.is_empty() {
            return GlyphBitmap { left: 0, top: 0, width: 0, height: 0, coverage: Vec::new() };
        }
        let (left, top) = (x0.floor() as i32, y0.floor() as i32);
        let (width, height) = ((x1.ceil() as i32 - left).max(1) as usize, (y1.ceil() as i32 - top).max(1) as usize);
        let mut r = Rasterizer::new(width, height);
        let o = |p: &Point| point(p.x - left as f32, p.y - top as f32);
        for s in &self.segments {
            match s {
                Segment::Line(a, b) => r.draw_line(o(a), o(b)),
                Segment::Quad(a, b, c) => r.draw_quad(o(a), o(b), o(c)),
                Segment::Cubic(a, b, c, d) => r.draw_cubic(o(a), o(b), o(c), o(d)),
            }
        }
        let mut coverage = vec![0u8; width * height];
        r.for_each_pixel(|i, a| coverage[i] = (a.min(1.0) * 255.0).round() as u8);
        GlyphBitmap { left, top, width, height, coverage }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.p(x, y);
        self.last = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.segments.push(Segment::Line(self.last, p));
        self.last = p;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (c, p) = (self.p(x1, y1), self.p(x, y));
        self.segments.push(Segment::Quad(self.last, c, p));
        self.last = p;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.segments.push(Segment::Cubic(self.last, c1, c2, p));
        self.last = p;
    }

    fn close(&mut self) {
        if self.last != self.start {
            self.segments.push(Segment::Line(self.last, self.start));
        }
        self.last = self.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_keep_what_was_used_since_the_last_turn() {
        let mut c: Gens<u32, u32> = Gens::new(3);
        for k in 0..3 {
            c.insert(k, k);
        }
        // Full: the next one turns the generations, and 0..3 are kept in the older one.
        c.insert(3, 3);
        assert_eq!(c.get(1), Ok(1), "a hit in the older generation moves forward");
        c.insert(4, 4);
        // Turned again: 1 was used since the last turn and stays; 0 and 2 weren't and go.
        c.insert(5, 5);
        assert_eq!(c.get(1), Ok(1));
        assert_eq!(c.get(0), Err(0));
        assert_eq!(c.get(2), Err(2));
        assert!(c.len() <= 6, "never more than two generations");
    }

    #[test]
    fn figures_are_tabular() {
        let fonts = Fonts::new();
        let style = TextStyle::new(30.0, 700);
        assert_eq!(fonts.measure("111", &style), fonts.measure("888", &style));
        // Montserrat's tabular figures are 700 units wide.
        assert!((fonts.measure("1", &style) - 21.0).abs() < 0.01);
    }

    #[test]
    fn weight_changes_width() {
        let fonts = Fonts::new();
        let text = "Nozzle";
        assert!(fonts.measure(text, &TextStyle::new(14.0, 700)) > fonts.measure(text, &TextStyle::new(14.0, 400)));
    }

    #[test]
    fn tracking_adds_per_character() {
        let fonts = Fonts::new();
        let plain = TextStyle::new(11.0, 700);
        let spaced = plain.tracking(0.07);
        let d = fonts.measure("LAST", &spaced) - fonts.measure("LAST", &plain);
        assert!((d - 4.0 * 0.07 * 11.0).abs() < 0.01, "{d}");
    }

    #[test]
    fn truncates_with_ellipsis() {
        let fonts = Fonts::new();
        let style = TextStyle::new(20.0, 700);
        let long = "a_very_long_file_name_for_the_print_card";
        let cut = fonts.truncate(long, &style, 120.0);
        assert!(cut.ends_with('…'));
        assert!(fonts.measure(&cut, &style) <= 120.01);
        assert_eq!(fonts.truncate("short", &style, 120.0), "short");
    }

    #[test]
    fn glyphs_have_ink() {
        let fonts = Fonts::new();
        let glyphs: Vec<_> = fonts.layout("Ab", &TextStyle::new(20.0, 600), 10.25, 30.0).collect();
        assert_eq!(glyphs.len(), 2);
        assert!(glyphs.iter().all(|g| g.bitmap.coverage.iter().any(|&c| c > 200)));
        // Capitals sit on the baseline and rise about the cap height (700 units).
        let a = &glyphs[0];
        assert_eq!(a.y + a.bitmap.height as i32, 30);
        assert!((a.bitmap.height as f32 - 14.0).abs() <= 1.0);
    }

    #[test]
    fn baseline_matches_css_line_boxes() {
        // A 20 px line in a 25 px box (leading-tight): half the extra space above.
        let b = baseline(100.0, 25.0, 20.0);
        assert!((b - (100.0 + (25.0 - 24.38) / 2.0 + 19.36)).abs() < 0.01);
    }

    #[test]
    fn chinese_text_uses_noto_with_ink() {
        let fonts = Fonts::new();
        let style = TextStyle::new(20.0, 600);
        assert!(fonts.measure("打印机", &style) > 40.0);
        let glyphs: Vec<_> = fonts.layout("中文", &style, 10.0, 30.0).collect();
        assert_eq!(glyphs.len(), 2);
        assert!(glyphs.iter().all(|g| g.bitmap.coverage.iter().any(|&c| c > 200)));
        let mixed = "Valve Oil 正在更新打印机";
        assert!(fonts.measure(mixed, &style) > fonts.measure("Valve Oil", &style));
    }

    #[test]
    fn each_character_takes_the_first_font_that_has_it() {
        let fonts = Fonts::new();
        let style = TextStyle::new(20.0, 700);
        let fonts_of = |text: &str| -> Vec<FontId> { fonts.shaped(text, &style).glyphs.iter().map(|g| g.0).collect() };
        assert!(fonts_of("Nozzle 111").iter().all(|&f| f == FontId::Montserrat));
        assert_eq!(fonts_of("中文"), [FontId::Noto; 2]);
        // Latin letters Noto's subset lacks, beside Chinese, still come from Montserrat rather than as .notdef boxes.
        let mixed = fonts.shaped("打印 Árvíztűrő €1 ▶", &style);
        assert_eq!(mixed.glyphs[..2].iter().map(|g| g.0).collect::<Vec<_>>(), [FontId::Noto; 2]);
        assert!(mixed.glyphs[2..].iter().all(|g| g.0 == FontId::Montserrat && g.1 != 0), "{:?}", mixed.glyphs);
        // Figures stay tabular in a line with Chinese.
        assert_eq!(fonts.measure("层 111", &style), fonts.measure("层 888", &style));
    }

    #[test]
    fn japanese_text_uses_mplus_only_in_japanese() {
        let fonts = Fonts::new();
        let style = TextStyle::new(20.0, 400);
        let fonts_of = |text: &str| -> Vec<FontId> { fonts.shaped(text, &style).glyphs.iter().map(|g| g.0).collect() };
        assert_eq!(fonts_of("温度"), [FontId::Noto; 2]);
        fonts.prefer_japanese(true);
        assert_eq!(fonts_of("温度"), [FontId::Mplus; 2]);
        assert_eq!(
            fonts_of("設定 ケース"),
            [FontId::Mplus, FontId::Mplus, FontId::Montserrat, FontId::Mplus, FontId::Mplus, FontId::Mplus]
        );
        // Simplified Chinese the subset lacks still comes from Noto.
        assert_eq!(fonts_of("设"), [FontId::Noto]);
        fonts.prefer_japanese(false);
        assert_eq!(fonts_of("温度"), [FontId::Noto; 2]);
        // The language picker's 日本語 shows in every language: 語 isn't in Noto's subset, so M PLUS 1 draws it.
        assert_eq!(fonts_of("日本語"), [FontId::Noto, FontId::Noto, FontId::Mplus]);
    }

    #[test]
    fn every_character_in_the_source_has_a_glyph() {
        // A character has a glyph when Noto has it, or M PLUS 1 has it for Japanese.
        fn has(fonts: &Fonts, ch: char) -> bool {
            let font = fonts.font_for_char(ch);
            fonts.face(font, 400).glyph_index(ch).is_some_and(|id| id.0 != 0)
        }
        fn walk(dir: &std::path::Path, missing: &mut Vec<String>, fonts: &Fonts, japanese: &Fonts) {
            for entry in std::fs::read_dir(dir).expect("source folder").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, missing, fonts, japanese);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source file");
                    for ch in text
                        .chars()
                        .filter(|&c| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF))
                    {
                        if !has(fonts, ch) && !has(japanese, ch) {
                            missing.push(format!("{ch} U+{:04X} in {}", ch as u32, path.display()));
                        }
                    }
                }
            }
        }
        let fonts = Fonts::new();
        let japanese = Fonts::new();
        japanese.prefer_japanese(true);
        let mut missing = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut missing, &fonts, &japanese);
        missing.dedup();
        // Make scripts/fonts/NotoSansSC-VF.ttf or scripts/fonts/MPLUS1-VF.ttf again as THIRD_PARTY_NOTICES.md says, and
        // it takes these in.
        assert!(missing.is_empty(), "no glyph for {missing:?}");
    }

    #[test]
    fn missing_glyphs_do_not_panic() {
        let fonts = Fonts::new();
        let style = TextStyle::new(16.0, 400);
        let _: Vec<_> = fonts.layout("中文 🫠 ?", &style, 0.0, 20.0).collect();
        assert!(fonts.measure("中文 🫠", &style) > 0.0);
    }
}
