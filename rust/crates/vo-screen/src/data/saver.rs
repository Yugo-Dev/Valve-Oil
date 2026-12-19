//! What the screensavers show beyond the printer's status: recent finished prints with their pictures (Gallery), the
//! printer's history in numbers (Stats), lines of the last print's G-code (Rain), and the operator's own picture
//! (Image). Each is read when the VO screen goes to sleep with the screensaver that shows it, or Settings draws it, from
//! Moonraker's history and the printer's own files.

use super::format;
use super::i18n::Language;
use super::job::FileMeta;
use crate::gfx::color::Color;
use crate::gfx::image::{image_id, Image};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

/// The most recent finished prints the Gallery goes through.
pub const GALLERY_JOBS: usize = 12;
/// How many jobs to read to find that many finished ones.
pub const HISTORY_READ: usize = 40;
/// A slicer thumbnail is drawn this many pixels square.
pub const THUMB_SIDE: usize = 340;
/// A timelapse's last frame is drawn inside this box, keeping its shape.
pub const PHOTO_BOX: (usize, usize) = (440, 330);
/// How much of the last print's G-code Rain reads, from the middle of the file.
const RAIN_READ: u64 = 48 * 1024;
/// The most lines Rain keeps.
const RAIN_LINES: usize = 600;
/// The longest line Rain draws, in characters, so a line fits its column.
pub const RAIN_CHARS: usize = 24;
/// A timelapse picture belongs to a print when it was written this long after the print ended, or less.
const TIMELAPSE_AFTER: f64 = 3.0 * 3600.0;
/// Larger pictures are refused rather than decoded.
const MAX_PICTURE: u64 = 8 * 1024 * 1024;
/// The Image screensaver's picture, in Moonraker's config root. VO UI crops it to the screen's shape, scales it to
/// [`IMAGE_BOX`], and saves it there as a JPEG.
pub const IMAGE_FILE: &str = "vo_screensaver.jpg";
/// The Image screensaver fills the screen, and a picture of another shape is fitted inside it.
pub const IMAGE_BOX: (usize, usize) = (800, 480);

/// A file's size and modified time, which tell whether a picture decoded from it is still the file's.
pub type Stamp = (u64, Option<SystemTime>);

/// The file's [`Stamp`], or None when there's no file.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((meta.len(), meta.modified().ok()))
}

/// A finished print for the Gallery.
#[derive(Clone, Debug, PartialEq)]
pub struct GalleryItem {
    pub filename: String,
    pub end_time: f64,
    pub print_duration: f64,
    /// The slicer's filament name ("QIDI PLA Matte White"), else its type.
    pub filament: Option<String>,
    pub color: Option<Color>,
    /// Grams, as the slicer estimated them.
    pub weight: Option<f64>,
    pub meta: FileMeta,
}

/// Moonraker's job totals (`server.history.totals`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Totals {
    pub jobs: u64,
    /// Seconds spent printing.
    pub print_time: f64,
    /// Millimetres of filament.
    pub filament: f64,
}

/// The lines Rain lets fall and the file they come from.
#[derive(Clone, Debug, PartialEq)]
pub struct Rain {
    pub file: String,
    pub lines: Vec<String>,
}

/// Everything the screensavers read, with the time it was read.
#[derive(Clone, Debug, Default)]
pub struct SaverData {
    pub gallery: Vec<GalleryItem>,
    /// Each print's picture, by file name: its timelapse's last frame when there is one, else its thumbnail.
    pub pictures: HashMap<String, Rc<Image>>,
    pub totals: Option<Totals>,
    /// When the first print in the history started.
    pub since: Option<f64>,
    /// Seconds printed on each of the last seven local days, today last.
    pub week: Option<[f64; 7]>,
    pub rain: Option<Rain>,
    /// Screensavers drawn small for Settings' screensaver page, and smaller for its row on Settings → Screen, while
    /// Settings shows them.
    pub previews: Vec<crate::screens::settings::saver::Preview>,
    /// When each part was last read ([`Part`]), seconds since the epoch: set by an answer, so a part refused or lost
    /// is asked for again the next time it's wanted.
    pub read_at: [Option<f64>; Part::COUNT],
    /// Answers each part still waits for.
    pub waiting: [u8; Part::COUNT],
    /// Each Gallery print's timelapse picture, found once for the list rather than with each slide.
    pub photos: Option<Photos>,
    /// The Image screensaver's file as last looked at, None when there's none.
    pub image_file: Option<Stamp>,
    /// The Image screensaver's picture and the file it was decoded from, with None for a file that didn't decode. It's
    /// 1.5 MB, so it's held only while it shows or Settings draws it.
    pub image: Option<(Stamp, Option<Rc<Image>>)>,
}

impl SaverData {
    /// The Image screensaver's picture, when it's decoded from the file there now.
    pub fn image(&self) -> Option<&Rc<Image>> {
        self.image.as_ref().filter(|(stamp, _)| Some(*stamp) == self.image_file).and_then(|(_, img)| img.as_ref())
    }

    /// Whether the Image screensaver has nothing to show: no file, or one that didn't decode.
    pub fn image_missing(&self) -> bool {
        self.image_file.is_none()
            || self.image.as_ref().is_some_and(|(stamp, img)| Some(*stamp) == self.image_file && img.is_none())
    }
}

/// Each Gallery print's timelapse picture (or None), by file name and end time.
pub type Photos = HashMap<(String, u64), Option<PathBuf>>;

/// A Gallery print's key in [`Photos`].
pub fn photo_key(item: &GalleryItem) -> (String, u64) {
    (item.filename.clone(), item.end_time.to_bits())
}

/// What the screensavers read, each read only for the screensaver that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Recent finished prints.
    Gallery,
    /// Totals, the first print, and the last week.
    Stats,
    /// The last print's G-code.
    Rain,
}

impl Part {
    pub const COUNT: usize = 3;
    pub const ALL: [Part; Part::COUNT] = [Part::Gallery, Part::Stats, Part::Rain];

    /// The part a screensaver shows, if any.
    pub fn of(saver: super::system::Saver) -> Option<Part> {
        match saver {
            super::system::Saver::Gallery => Some(Part::Gallery),
            super::system::Saver::Stats => Some(Part::Stats),
            super::system::Saver::Rain => Some(Part::Rain),
            _ => None,
        }
    }
}

/// The finished prints of a `server.history.list` answer, newest first.
pub fn gallery(result: &Value) -> Vec<GalleryItem> {
    let jobs = result.get("jobs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    jobs.iter()
        .filter(|j| j.get("status").and_then(Value::as_str) == Some("completed"))
        .filter_map(|j| {
            let filename = j.get("filename")?.as_str()?.to_string();
            let m = j.get("metadata").unwrap_or(&Value::Null);
            let meta = FileMeta::parse(&filename, m);
            let first = |v: &Value| -> Option<String> {
                let s = match v {
                    Value::String(s) => s.split(';').next()?.to_string(),
                    Value::Array(a) => a.first()?.as_str()?.to_string(),
                    _ => return None,
                };
                let s = s.trim().trim_matches('"').trim().to_string();
                (!s.is_empty()).then_some(s)
            };
            let filament = first(&m["filament_name"]).or_else(|| meta.filament_type.clone());
            let color = meta.filament_colors.first().and_then(|c| super::qbox::color(&Value::String(c.clone())));
            Some(GalleryItem {
                end_time: j.get("end_time").and_then(Value::as_f64)?,
                print_duration: j.get("print_duration").and_then(Value::as_f64).unwrap_or(0.0),
                filament,
                color,
                weight: meta.filament_weight_total.filter(|w| *w > 0.0),
                filename,
                meta,
            })
        })
        .take(GALLERY_JOBS)
        .collect()
}

/// `server.history.totals`. Moonraker sums its totals as floats, so `total_jobs` comes as `12.0`, not `12`.
pub fn totals(result: &Value) -> Option<Totals> {
    let t = result.get("job_totals")?;
    let jobs = t.get("total_jobs")?;
    Some(Totals {
        jobs: jobs.as_u64().or_else(|| jobs.as_f64().filter(|n| *n >= 0.0).map(|n| n.round() as u64))?,
        print_time: t.get("total_print_time").and_then(Value::as_f64).unwrap_or(0.0),
        filament: t.get("total_filament_used").and_then(Value::as_f64).unwrap_or(0.0),
    })
}

/// The first job's start time, from `server.history.list` in ascending order.
pub fn first_start(result: &Value) -> Option<f64> {
    result.get("jobs")?.as_array()?.first()?.get("start_time")?.as_f64()
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's `days_from_civil`).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The local day an epoch time falls on, as days since 1970-01-01.
pub fn local_day(epoch: f64) -> i64 {
    let (y, m, d, _, _) = format::local_time(epoch);
    days_from_civil(y, m, d)
}

/// The weekday's letter for a day since 1970-01-01, a Thursday.
pub fn weekday_letter(day: i64, language: Language) -> &'static str {
    (match language {
        Language::Hungarian => ["Cs", "P", "Szo", "V", "H", "K", "Sze"],
        Language::Chinese => ["四", "五", "六", "日", "一", "二", "三"],
        Language::Japanese => ["木", "金", "土", "日", "月", "火", "水"],
        Language::English => ["T", "F", "S", "S", "M", "T", "W"],
        Language::Russian => ["Ч", "П", "С", "В", "П", "В", "С"],
    })[day.rem_euclid(7) as usize]
}

/// Seconds printed on each of the seven local days up to `now`'s, today last, from `server.history.list` (each job's
/// print time counts on the day it started).
pub fn week(result: &Value, now: f64) -> [f64; 7] {
    let today = local_day(now);
    let mut out = [0.0; 7];
    for j in result.get("jobs").and_then(Value::as_array).into_iter().flatten() {
        let (Some(start), Some(secs)) = (j["start_time"].as_f64(), j["print_duration"].as_f64()) else { continue };
        let back = today - local_day(start);
        if (0..7).contains(&back) {
            out[6 - back as usize] += secs.max(0.0);
        }
    }
    out
}

/// The month and year an epoch time falls in: "March 2026".
pub fn month_year(epoch: f64, language: Language) -> String {
    const ENGLISH: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const RUSSIAN: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    let (y, m, _, _, _) = format::local_time(epoch);
    let months = match language {
        // Chinese writes the month as a number between the year and 月.
        Language::Chinese => return format!("{y}年{}月", m.clamp(1, 12)),
        Language::Japanese => return format!("{y}年{}月", m.clamp(1, 12)),
        Language::Hungarian => [
            "január",
            "február",
            "március",
            "április",
            "május",
            "június",
            "július",
            "augusztus",
            "szeptember",
            "október",
            "november",
            "december",
        ],
        Language::English => ENGLISH,
        Language::Russian => RUSSIAN,
    };
    format!("{} {y}", months[(m.clamp(1, 12) - 1) as usize])
}

/// The lines Rain shows from a piece of G-code: moves, the slicer's feature and layer comments, and fan and
/// acceleration changes, without trailing comments, cut to [`RAIN_CHARS`]. The first line is skipped, as the piece
/// may start mid-line.
pub fn rain_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let line = line.trim();
        let keep = if let Some(comment) = line.strip_prefix(';') {
            comment.starts_with("TYPE:") || comment.starts_with("LAYER_CHANGE") || comment.starts_with("LAYER:")
        } else {
            ["G0 ", "G1 ", "G2 ", "G3 ", "M106", "M204", "G92"].iter().any(|p| line.starts_with(p))
        };
        if !keep {
            continue;
        }
        let code = if line.starts_with(';') { line } else { line.split(';').next().unwrap_or("").trim_end() };
        if code.is_empty() {
            continue;
        }
        out.push(cut(code));
        if out.len() >= RAIN_LINES {
            break;
        }
    }
    out
}

/// A line cut to [`RAIN_CHARS`] at the last whole word that fits, or at the limit when one word is longer.
fn cut(line: &str) -> String {
    if line.chars().count() <= RAIN_CHARS {
        return line.to_string();
    }
    let head: String = line.chars().take(RAIN_CHARS + 1).collect();
    match head.rfind(' ') {
        Some(at) if at > 0 => head[..at].to_string(),
        _ => line.chars().take(RAIN_CHARS).collect(),
    }
}

/// Reads Rain's lines from the middle of a G-code file. None when it can't be read or holds no moves.
pub fn read_rain(path: &Path, file: &str) -> Option<Rain> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let at = (len / 2).saturating_sub(RAIN_READ / 2);
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = Vec::with_capacity(RAIN_READ as usize);
    f.take(RAIN_READ).read_to_end(&mut buf).ok()?;
    let lines = rain_lines(&String::from_utf8_lossy(&buf));
    (lines.len() >= 20).then(|| Rain { file: file.to_string(), lines })
}

/// The timelapse picture Moonraker's timelapse wrote for a print, in `dir`, written within [`TIMELAPSE_AFTER`] of the
/// print's end. The newest such picture wins. Moonraker's timelapse, QIDI's and moonraker-timelapse alike, names it
/// `timelapse_<file>_<date>.jpg` with the file's whole name (`timelapse_stand.gcode.3mf_20261205_1430.jpg`), beside
/// the `.mp4`. A picture named for the file without its `.gcode` or `.gcode.3mf` (`timelapse_stand_20261205_1430.jpg`)
/// is taken too. The date, `%Y%m%d_%H%M` unless set otherwise, holds no dot, which tells `stand.gcode`'s pictures from
/// `stand_2.gcode`'s.
pub fn timelapse_picture(dir: &Path, filename: &str, end_time: f64) -> Option<std::path::PathBuf> {
    timelapse_pictures(dir, &[(filename, end_time)]).pop().flatten()
}

/// [`timelapse_picture`] for each of `prints` (file name, end time), in order, from one read of `dir`.
pub fn timelapse_pictures(dir: &Path, prints: &[(&str, f64)]) -> Vec<Option<PathBuf>> {
    let names: Vec<(String, String)> = prints
        .iter()
        .map(|(filename, _)| {
            let base = filename.rsplit('/').next().unwrap_or(filename);
            (format!("timelapse_{base}_"), format!("timelapse_{}_", format::display_name(filename)))
        })
        .collect();
    let mut best: Vec<Option<(f64, PathBuf)>> = vec![None; prints.len()];
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![None; prints.len()] };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_ascii_lowercase().ends_with(".jpg") {
            continue;
        }
        let picture = &name[..name.len() - ".jpg".len()];
        let mut written = None;
        for (i, (named, stem)) in names.iter().enumerate() {
            let date = picture.strip_prefix(named.as_str()).or_else(|| picture.strip_prefix(stem.as_str()));
            if date.is_none_or(|date| date.is_empty() || date.contains('.')) {
                continue;
            }
            // Read once a name matches, and only once.
            let Some(at) = *written.get_or_insert_with(|| {
                entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64())
            }) else {
                break;
            };
            let end_time = prints[i].1;
            if at + 60.0 < end_time || at > end_time + TIMELAPSE_AFTER {
                continue;
            }
            if best[i].as_ref().is_none_or(|(t, _)| at > *t) {
                best[i] = Some((at, entry.path()));
            }
        }
    }
    best.into_iter().map(|b| b.map(|(_, p)| p)).collect()
}

/// Fits `w` by `h` inside `bw` by `bh`, keeping its shape.
pub fn fit(w: usize, h: usize, bw: usize, bh: usize) -> (usize, usize) {
    if w == 0 || h == 0 {
        return (bw, bh);
    }
    let k = (bw as f64 / w as f64).min(bh as f64 / h as f64);
    (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1))
}

/// A timelapse JPEG decoded and fitted inside [`PHOTO_BOX`] ([`decode_jpeg`]).
pub fn decode_photo(path: &Path) -> Option<Image> {
    decode_jpeg(path, PHOTO_BOX)
}

/// The Image screensaver's picture decoded and fitted inside [`IMAGE_BOX`] ([`decode_jpeg`]). VO UI saves it at that
/// size, so it's normally used as it comes.
pub fn decode_image(path: &Path) -> Option<Image> {
    decode_jpeg(path, IMAGE_BOX)
}

/// A JPEG decoded and fitted inside `bounds`. libjpeg-turbo decodes it already scaled down, to the smallest of its
/// eighths that leaves at least [`PHOTO_OVERSAMPLE`] source pixels across each pixel drawn, straight into the canvas's
/// byte order, and that is averaged down to the box as a full-size decode was. A 1080p frame takes about 2 MB on the
/// way instead of 17.
fn decode_jpeg(path: &Path, bounds: (usize, usize)) -> Option<Image> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_PICTURE {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let mut decoder = turbojpeg::Decompressor::new().ok()?;
    let header = decoder.read_header(&data).ok()?;
    let (fw, fh) = fit(header.width, header.height, bounds.0, bounds.1);
    let factor = photo_scale(header.width, header.height, fw, fh);
    decoder.set_scaling_factor(factor).ok()?;
    let (w, h) = (factor.scale(header.width), factor.scale(header.height));
    let mut bgra = vec![0u8; w * h * 4];
    let out = turbojpeg::Image {
        pixels: bgra.as_mut_slice(),
        width: w,
        pitch: w * 4,
        height: h,
        format: turbojpeg::PixelFormat::BGRA,
    };
    decoder.decompress(&data, out).ok()?;
    drop(data);
    let id = image_id(&(path, meta.len(), meta.modified().ok()));
    let decoded = Image::from_bgra(id, w, h, bgra);
    Some(if (w, h) == (fw, fh) { decoded } else { decoded.resized(fw, fh) })
}

/// Source pixels a decoded photo keeps across each pixel it's drawn at, at least.
const PHOTO_OVERSAMPLE: usize = 2;

/// The smallest scale libjpeg-turbo offers, up to whole size, that keeps [`PHOTO_OVERSAMPLE`] source pixels for each
/// of `fw` by `fh`, or whole size when none does.
fn photo_scale(w: usize, h: usize, fw: usize, fh: usize) -> turbojpeg::ScalingFactor {
    let mut factors: Vec<_> =
        turbojpeg::Decompressor::supported_scaling_factors().into_iter().filter(|f| f.num() <= f.denom()).collect();
    factors.sort_by_key(|f| f.num() * 840 / f.denom());
    factors
        .into_iter()
        .find(|f| f.scale(w) >= fw * PHOTO_OVERSAMPLE && f.scale(h) >= fh * PHOTO_OVERSAMPLE)
        .unwrap_or(turbojpeg::ScalingFactor::ONE)
}

/// A slicer thumbnail decoded at [`THUMB_SIDE`] (or, for test fixtures, an SVG).
pub fn decode_thumbnail(path: &Path) -> Option<Image> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_PICTURE {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let id = image_id(&(path, meta.len(), meta.modified().ok(), THUMB_SIDE));
    if path.extension().is_some_and(|e| e == "svg") {
        let pixmap = crate::gfx::svg::render(std::str::from_utf8(&data).ok()?, THUMB_SIDE as u32, THUMB_SIDE as u32)?;
        return Some(Image::from_pixmap(&pixmap, id));
    }
    let img = Image::from_png(&data, id, 1024)?;
    Some(img.resized(THUMB_SIDE, THUMB_SIDE))
}

/// A print's picture: its timelapse's last frame (`photo`, from [`timelapse_pictures`]) when one was saved, else its
/// slicer thumbnail.
pub fn picture(gcodes: Option<&Path>, photo: Option<&Path>, item: &GalleryItem) -> Option<Image> {
    if let Some(img) = photo.and_then(decode_photo) {
        return Some(img);
    }
    let thumb = item.meta.thumbnail_for(THUMB_SIDE as u32)?;
    decode_thumbnail(&gcodes?.join(item.meta.thumbnail_path(thumb)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The old decode: whole size, then averaged down.
    fn decode_photo_whole(path: &Path) -> Image {
        let data = std::fs::read(path).unwrap();
        let img = turbojpeg::decompress(&data, turbojpeg::PixelFormat::RGBA).unwrap();
        let (w, h) = (img.width, img.height);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for row in 0..h {
            rgba.extend_from_slice(&img.pixels[row * img.pitch..row * img.pitch + w * 4]);
        }
        let (fw, fh) = fit(w, h, PHOTO_BOX.0, PHOTO_BOX.1);
        Image::new(1, w, h, rgba).resized(fw, fh)
    }

    /// How a scaled decode compares with a whole one, for `VO_SCREEN_PHOTOS` (a folder of JPEGs):
    /// `VO_SCREEN_PHOTOS=dir cargo test -p vo-screen --release -- --ignored photo_decode --nocapture`.
    #[test]
    #[ignore]
    fn photo_decode_against_a_whole_decode() {
        let dir = std::env::var("VO_SCREEN_PHOTOS").expect("VO_SCREEN_PHOTOS");
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let (a, b) = (decode_photo(&path).unwrap(), decode_photo_whole(&path));
            assert_eq!((a.width, a.height), (b.width, b.height));
            // Both side by side, for a look, with `VO_SCREEN_PHOTOS_OUT` (a folder).
            if let Some(out) = std::env::var_os("VO_SCREEN_PHOTOS_OUT") {
                let mut rgba = Vec::new();
                for y in 0..a.height {
                    for img in [&a, &b] {
                        for px in img.bgra()[y * img.width * 4..(y + 1) * img.width * 4].chunks_exact(4) {
                            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                        }
                    }
                }
                let name = path.file_name().unwrap().to_string_lossy().replace(".jpg", ".png");
                let file = std::fs::File::create(std::path::Path::new(&out).join(name)).unwrap();
                let mut enc = png::Encoder::new(file, (a.width * 2) as u32, a.height as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.write_header().unwrap().write_image_data(&rgba).unwrap();
            }
            let (mut sq, mut worst, mut off) = (0f64, 0u8, 0usize);
            for (x, y) in a.bgra().iter().zip(b.bgra()) {
                let d = x.abs_diff(*y);
                sq += (d as f64).powi(2);
                worst = worst.max(d);
                off += (d > 8) as usize;
            }
            let mse = sq / a.bgra().len() as f64;
            let psnr = 10.0 * (255f64.powi(2) / mse.max(1e-9)).log10();
            let t = std::time::Instant::now();
            for _ in 0..5 {
                decode_photo(&path);
            }
            let scaled = t.elapsed() / 5;
            let t = std::time::Instant::now();
            for _ in 0..5 {
                decode_photo_whole(&path);
            }
            let whole = t.elapsed() / 5;
            println!(
                "{}: {}x{}, PSNR {psnr:.1} dB, largest difference {worst}, channels off by more than 8: {off}, \
                 {scaled:?} against {whole:?}",
                path.display(),
                a.width,
                a.height
            );
        }
    }

    #[test]
    fn the_gallery_takes_finished_prints_with_their_filament() {
        let v = json!({"jobs": [
            {"filename": "a.gcode", "status": "cancelled", "end_time": 5.0},
            {"filename": "stand.gcode", "status": "completed", "end_time": 4.0, "print_duration": 8040.0,
             "metadata": {"filament_name": "\"QIDI PLA Matte White\";\"QIDI PLA\"", "filament_colors": ["#F2F2F2"], "filament_weight_total": 18.4}},
            {"filename": "b.gcode", "status": "completed", "end_time": 3.0, "metadata": {"filament_type": "PETG"}}
        ]});
        let g = gallery(&v);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].filament.as_deref(), Some("QIDI PLA Matte White"));
        assert_eq!(g[0].color, Color::parse("#f2f2f2"));
        assert_eq!(g[0].weight, Some(18.4));
        assert_eq!(g[1].filament.as_deref(), Some("PETG"));
    }

    #[test]
    fn rain_keeps_moves_and_feature_comments() {
        let text = "1.2 E0.5\nG1 X10.5 Y20.25 E0.0312 ; perimeter\n;TYPE:Outer wall\nM73 P50\n; some note\nG0 F21000 X1 Y2\nM106 S255\n";
        assert_eq!(rain_lines(text), ["G1 X10.5 Y20.25 E0.0312", ";TYPE:Outer wall", "G0 F21000 X1 Y2", "M106 S255"]);
        let long = format!("x\nG1 X{}", "1".repeat(60));
        assert_eq!(rain_lines(&long)[0], "G1");
        assert_eq!(rain_lines("x\nG1 X243.834 Y165.531 E.05034"), ["G1 X243.834 Y165.531"]);
    }

    #[test]
    fn days_and_letters() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 7), 20794);
        assert_eq!(weekday_letter(0, Language::English), "T");
        assert_eq!(weekday_letter(days_from_civil(2026, 12, 7), Language::English), "M");
        assert_eq!(weekday_letter(days_from_civil(2026, 12, 7), Language::Russian), "П");
        assert_eq!(weekday_letter(0, Language::Chinese), "四");
        assert_eq!(weekday_letter(days_from_civil(2026, 12, 7), Language::Chinese), "一");
        let (y, m, _, _, _) = format::local_time(1_790_000_000.0);
        assert_eq!(month_year(1_790_000_000.0, Language::Chinese), format!("{y}年{m}月"));
    }

    #[test]
    fn totals_and_fit() {
        let t = totals(
            &json!({"job_totals": {"total_jobs": 612, "total_print_time": 4622400.0, "total_filament_used": 8.2e6}}),
        );
        assert_eq!(t, Some(Totals { jobs: 612, print_time: 4622400.0, filament: 8.2e6 }));
        // As the Smart 5's Moonraker sends them.
        let t = totals(
            &json!({"job_totals": {"total_jobs": 12.0, "total_print_time": 17149.6, "total_filament_used": 45648.2}}),
        );
        assert_eq!(t.map(|t| t.jobs), Some(12));
        assert_eq!(totals(&json!({"job_totals": {"total_jobs": -1.0}})), None);
        assert_eq!(fit(1920, 1080, 440, 330), (440, 248));
        assert_eq!(fit(640, 480, 440, 330), (440, 330));
    }

    #[test]
    fn the_image_screensavers_picture_fits_the_screen() {
        let dir = std::env::temp_dir().join(format!("vo-saver-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(IMAGE_FILE);
        assert_eq!(stamp(&path), None);
        // A square picture put there by hand is fitted inside the screen, not stretched across it.
        let (w, h) = (960, 960);
        let pixels = vec![200u8; w * h * 3];
        let image = turbojpeg::Image {
            pixels: pixels.as_slice(),
            width: w,
            pitch: w * 3,
            height: h,
            format: turbojpeg::PixelFormat::RGB,
        };
        std::fs::write(&path, &turbojpeg::compress(image, 80, turbojpeg::Subsamp::Sub2x2).unwrap()[..]).unwrap();
        let img = decode_image(&path).unwrap();
        assert_eq!((img.width, img.height), (480, 480));
        // A file that isn't a JPEG doesn't decode.
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(decode_image(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
        // The fixture is the size VO UI saves.
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/saver-image.jpg");
        let img = decode_image(&fixture).unwrap();
        assert_eq!((img.width, img.height), IMAGE_BOX);
    }

    #[test]
    fn the_image_is_the_files_only_while_the_file_is_the_same() {
        let old: Stamp = (100, None);
        let new: Stamp = (200, None);
        let img = Rc::new(Image::from_bgra(1, 1, 1, vec![0, 0, 0, 255]));
        let mut d = SaverData { image_file: Some(new), image: Some((old, Some(img))), ..SaverData::default() };
        assert!(d.image().is_none(), "a picture of the file before isn't shown");
        assert!(!d.image_missing(), "the new file is still to be read");
        d.image = Some((new, None));
        assert!(d.image_missing(), "the new file didn't decode");
        d.image_file = None;
        assert!(d.image_missing());
    }

    #[test]
    fn a_print_takes_its_timelapse_picture_written_after_it_ended() {
        let dir = std::env::temp_dir().join(format!("vo-saver-timelapse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A 64 by 36 frame, mid grey.
        let pixels = vec![128u8; 64 * 36 * 3];
        let image = turbojpeg::Image {
            pixels: pixels.as_slice(),
            width: 64,
            pitch: 64 * 3,
            height: 36,
            format: turbojpeg::PixelFormat::RGB,
        };
        let jpeg = turbojpeg::compress(image, 80, turbojpeg::Subsamp::Sub2x2).unwrap();
        let end = 1_796_000_000.0;
        let at = |secs: f64| std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(secs);
        let write = |name: &str, written: f64| {
            let path = dir.join(name);
            std::fs::write(&path, &jpeg[..]).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(at(written)).unwrap();
        };
        // An earlier print of the same file, another file's, and this print's, as Moonraker's timelapse names them:
        // the print's file name whole, then the date.
        write("timelapse_stand.gcode.3mf_20261101_0900.jpg", end - 30.0 * 86400.0);
        write("timelapse_planter.gcode.3mf_20261205_1431.jpg", end + 60.0);
        write("timelapse_stand.gcode.3mf_20261205_1430.mp4", end + 90.0);
        write("timelapse_stand.gcode.3mf_20261205_1430.jpg", end + 90.0);
        // Another file whose name starts with this one's.
        write("timelapse_stand_2.gcode.3mf_20261205_1432.jpg", end + 120.0);
        let found = timelapse_picture(&dir, "Stands/stand.gcode.3mf", end).unwrap();
        assert_eq!(found.file_name().unwrap(), "timelapse_stand.gcode.3mf_20261205_1430.jpg");
        assert!(timelapse_picture(&dir, "stand.gcode.3mf", end - 10.0 * 86400.0).is_none());
        // A plain G-code file's, and one named for the file without its extension.
        write("timelapse_cube.gcode_20261205_1430.jpg", end + 90.0);
        let cube = timelapse_picture(&dir, "cube.gcode", end).unwrap();
        assert_eq!(cube.file_name().unwrap(), "timelapse_cube.gcode_20261205_1430.jpg");
        write("timelapse_hook_20261205_1430.jpg", end + 90.0);
        let hook = timelapse_picture(&dir, "hook.gcode", end).unwrap();
        assert_eq!(hook.file_name().unwrap(), "timelapse_hook_20261205_1430.jpg");
        // "stand_2.gcode.3mf"'s picture isn't "stand"'s, though its name starts "timelapse_stand_".
        assert!(timelapse_picture(&dir, "stand", end + 30.0).is_none());
        let img = decode_photo(&found).unwrap();
        assert_eq!((img.width, img.height), (440, 248));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
