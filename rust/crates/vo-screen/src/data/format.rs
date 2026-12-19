//! Numbers and times worded as VO UI words them (`ui/src/lib/format.ts`).

use super::i18n::{plural, Language};

/// `fmtDuration`: "4 h 05 m", "12 min", "30 s", or "—".
pub fn duration(seconds: f64, language: Language) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "—".into();
    }
    let s = seconds.round() as u64;
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 {
        match language {
            Language::Hungarian => format!("{h} ó {m:02} p"),
            Language::Chinese => format!("{h} 小时 {m:02} 分钟"),
            Language::Japanese => format!("{h} 時間 {m:02} 分"),
            Language::English => format!("{h} h {m:02} m"),
            Language::Russian => format!("{h} ч {m:02} мин"),
        }
    } else if m > 0 {
        match language {
            Language::Hungarian => format!("{m} perc"),
            Language::Chinese => format!("{m} 分钟"),
            Language::Japanese => format!("{m} 分"),
            Language::English => format!("{m} min"),
            Language::Russian => format!("{m} мин"),
        }
    } else {
        match language {
            Language::Hungarian => format!("{s} mp"),
            Language::Chinese => format!("{s} 秒"),
            Language::Japanese => format!("{s} 秒"),
            Language::English => format!("{s} s"),
            Language::Russian => format!("{s} с"),
        }
    }
}

/// `fmtAgo`: how long before `now` an epoch time was.
pub fn ago(epoch: f64, now: f64, language: Language) -> String {
    let d = now - epoch;
    if d < 90.0 {
        match language {
            Language::Chinese => "刚刚".into(),
            Language::Japanese => "たった今".into(),
            _ => language.select("just now", "только что").into(),
        }
    } else if d < 3600.0 {
        let n = (d / 60.0).round() as u64;
        match language {
            Language::Hungarian => format!("{n} perce"),
            Language::Chinese => format!("{n} 分钟前"),
            Language::Japanese => format!("{n} 分前"),
            Language::English => format!("{n} min ago"),
            Language::Russian => format!("{n} {} назад", plural(n, "минуту", "минуты", "минут")),
        }
    } else if d < 86400.0 {
        let n = (d / 3600.0).round() as u64;
        match language {
            Language::Hungarian => format!("{n} órája"),
            Language::Chinese => format!("{n} 小时前"),
            Language::Japanese => format!("{n} 時間前"),
            Language::English => format!("{n} h ago"),
            Language::Russian => format!("{n} {} назад", plural(n, "час", "часа", "часов")),
        }
    } else if d < 86400.0 * 14.0 {
        let n = (d / 86400.0).round() as u64;
        match language {
            Language::Hungarian if n == 1 => "1 napja".into(),
            Language::English if n == 1 => "1 day ago".into(),
            Language::Hungarian => format!("{n} napja"),
            Language::Chinese => format!("{n} 天前"),
            Language::Japanese => format!("{n} 日前"),
            Language::English => format!("{n} days ago"),
            Language::Russian => format!("{n} {} назад", plural(n, "день", "дня", "дней")),
        }
    } else {
        let (y, mo, day, _, _) = local_time(epoch);
        match language {
            Language::Hungarian => format!("{y}. {mo:02}. {day:02}."),
            Language::Chinese => format!("{y}/{mo:02}/{day:02}"),
            Language::Japanese => format!("{y}/{mo:02}/{day:02}"),
            Language::English => format!("{mo}/{day}/{y}"),
            Language::Russian => format!("{day:02}.{mo:02}.{y}"),
        }
    }
}

/// `displayName`: a file's name without folders and without `.gcode` or `.gcode.3mf`.
pub fn display_name(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let lower = base.to_ascii_lowercase();
    for ext in [".gcode.3mf", ".gcode"] {
        if lower.ends_with(ext) {
            return base[..base.len() - ext.len()].to_string();
        }
    }
    base.to_string()
}

/// A weight in grams as VO UI's Spoolman card shows it: "412 g", "1 kg", "1.2 kg".
pub fn weight(grams: f64, language: Language) -> String {
    let (g_unit, kg_unit) = match language {
        Language::Hungarian => ("g", "kg"),
        Language::Chinese => ("g", "kg"),
        Language::Japanese => ("g", "kg"),
        Language::English => ("g", "kg"),
        Language::Russian => ("г", "кг"),
    };
    if grams >= 1000.0 {
        let kg = grams / 1000.0;
        if (kg - kg.round()).abs() < 0.05 {
            format!("{} {kg_unit}", kg.round())
        } else {
            format!("{kg:.1} {kg_unit}")
        }
    } else {
        format!("{} {g_unit}", grams.round())
    }
}

/// Seconds since the epoch now.
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// The printer's zone, followed when it changes (the C library's `localtime_r` reads `/etc/localtime` once and keeps it).
static LOCAL: std::sync::Mutex<Option<vo_common::tz::Local>> = std::sync::Mutex::new(None);

/// The printer's offset from UTC in seconds at `time`.
fn local_offset(time: i64) -> i64 {
    let mut local = LOCAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    local.get_or_insert_with(vo_common::tz::Local::new).offset(time)
}

/// Look at `/etc/localtime` again at the next local time, as after setting the zone.
pub fn zone_changed() {
    *LOCAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// Local (year, month, day, hour, minute) of an epoch time, by the printer's time zone (`/etc/localtime`).
pub fn local_time(epoch: f64) -> (i32, u32, u32, u32, u32) {
    let time = epoch.floor() as i64;
    let (year, month, day, hour, minute, _) = vo_common::tz::civil(time + local_offset(time));
    (year as i32, month, day, hour, minute)
}

/// The clock: "14:32" on a 24-hour printer, as the mockups show it, and "2:32 PM" on a 12-hour one.
pub fn clock(epoch: f64, twelve: bool, language: Language) -> String {
    let (_, _, _, h, m) = local_time(epoch);
    hour_minute(h, m, twelve, language)
}

/// The clock's digits and the half of the day apart, to draw at different sizes: ("2:32", "PM") on a 12-hour
/// printer and ("14:32", "") on a 24-hour one. [`half_first`] says which side the half goes.
pub fn clock_parts(epoch: f64, twelve: bool, language: Language) -> (String, &'static str) {
    let (_, _, _, h, m) = local_time(epoch);
    if !twelve {
        return (format!("{h}:{m:02}"), "");
    }
    let (h, half) = twelve_hour(h, language);
    (format!("{h}:{m:02}"), half)
}

/// Whether `language` writes the half of the day before the time, as Hungarian, Chinese, and Japanese do.
pub fn half_first(language: Language) -> bool {
    matches!(language, Language::Hungarian | Language::Chinese | Language::Japanese)
}

/// The two halves of the day as `language` writes them on a 12-hour clock.
pub fn halves(language: Language) -> [&'static str; 2] {
    [twelve_hour(0, language).1, twelve_hour(12, language).1]
}

/// An hour and minute on the printer's clock.
pub fn hour_minute(h: u32, m: u32, twelve: bool, language: Language) -> String {
    if !twelve {
        return format!("{h}:{m:02}");
    }
    let (h, half) = twelve_hour(h, language);
    if half_first(language) {
        return format!("{half} {h}:{m:02}");
    }
    format!("{h}:{m:02} {half}")
}

/// A whole hour of the day on the printer's clock, as VO UI's `fmtHour`: "10 PM" on a 12-hour printer, "22:00" and
/// "08:00" on a 24-hour one.
pub fn hour(h: u32, twelve: bool, language: Language) -> String {
    if !twelve {
        return format!("{h:02}:00");
    }
    let (h, half) = twelve_hour(h, language);
    if half_first(language) {
        return format!("{half} {h}");
    }
    format!("{h} {half}")
}

/// The hour on a 12-hour clock and the half of the day it's in.
fn twelve_hour(h: u32, language: Language) -> (u32, &'static str) {
    let half = match (language, h < 12) {
        (Language::Russian, true) => "ДП",
        (Language::Russian, false) => "ПП",
        (Language::Hungarian, true) => "de.",
        (Language::Hungarian, false) => "du.",
        (Language::Chinese, true) => "上午",
        (Language::Japanese, true) => "午前",
        (Language::Chinese, false) => "下午",
        (Language::Japanese, false) => "午後",
        (_, true) => "AM",
        (_, false) => "PM",
    };
    (if h.is_multiple_of(12) { 12 } else { h % 12 }, half)
}

/// Seconds until the local minute changes after `epoch`, for waking the clock.
pub fn to_next_minute(epoch: f64) -> f64 {
    60.0 - epoch.rem_euclid(60.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_clocks() {
        assert_eq!(hour_minute(14, 32, false, Language::English), "14:32");
        assert_eq!(hour_minute(9, 5, false, Language::English), "9:05");
        assert_eq!(hour_minute(0, 0, false, Language::English), "0:00");
        assert_eq!(hour_minute(14, 32, true, Language::English), "2:32 PM");
        assert_eq!(hour_minute(9, 5, true, Language::English), "9:05 AM");
        assert_eq!(hour_minute(0, 0, true, Language::English), "12:00 AM");
        assert_eq!(hour_minute(12, 0, true, Language::English), "12:00 PM");
        assert_eq!(hour_minute(23, 59, true, Language::English), "11:59 PM");
        assert_eq!(hour_minute(14, 32, true, Language::Russian), "2:32 ПП");
        assert_eq!(hour_minute(14, 32, true, Language::Hungarian), "du. 2:32");
        assert_eq!(hour_minute(9, 5, true, Language::Hungarian), "de. 9:05");
        assert_eq!(hour_minute(14, 32, true, Language::Chinese), "下午 2:32");
        assert_eq!(hour_minute(9, 5, true, Language::Chinese), "上午 9:05");
        assert_eq!(hour(22, false, Language::English), "22:00");
        assert_eq!(hour(8, false, Language::Russian), "08:00");
        assert_eq!(hour(22, true, Language::English), "10 PM");
        assert_eq!(hour(0, true, Language::English), "12 AM");
        assert_eq!(hour(12, true, Language::Russian), "12 ПП");
        assert_eq!(hour(8, true, Language::Hungarian), "de. 8");
        assert_eq!(hour(22, true, Language::Chinese), "下午 10");
        assert_eq!(hour(8, true, Language::Chinese), "上午 8");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(4.0 * 3600.0 + 5.0 * 60.0 + 10.0, Language::English), "4 h 05 m");
        assert_eq!(duration(12.0 * 60.0 + 3.0, Language::English), "12 min");
        assert_eq!(duration(30.0, Language::English), "30 s");
        assert_eq!(duration(-1.0, Language::English), "—");
        assert_eq!(duration(12.0 * 60.0, Language::Russian), "12 мин");
        assert_eq!(duration(4.0 * 3600.0 + 5.0 * 60.0, Language::Hungarian), "4 ó 05 p");
        assert_eq!(duration(4.0 * 3600.0 + 5.0 * 60.0 + 10.0, Language::Chinese), "4 小时 05 分钟");
        assert_eq!(duration(12.0 * 60.0 + 3.0, Language::Chinese), "12 分钟");
        assert_eq!(duration(30.0, Language::Chinese), "30 秒");
        assert_eq!(duration(-1.0, Language::Chinese), "—");
    }

    #[test]
    fn agos() {
        assert_eq!(ago(1000.0, 1030.0, Language::English), "just now");
        assert_eq!(ago(0.0, 600.0, Language::English), "10 min ago");
        assert_eq!(ago(0.0, 7200.0, Language::English), "2 h ago");
        assert_eq!(ago(0.0, 86400.0, Language::English), "1 day ago");
        assert_eq!(ago(0.0, 2.2 * 86400.0, Language::English), "2 days ago");
        assert_eq!(ago(0.0, 2.2 * 86400.0, Language::Russian), "2 дня назад");
        assert_eq!(ago(0.0, 2.2 * 86400.0, Language::Hungarian), "2 napja");
        assert_eq!(ago(1000.0, 1030.0, Language::Chinese), "刚刚");
        assert_eq!(ago(0.0, 600.0, Language::Chinese), "10 分钟前");
        assert_eq!(ago(0.0, 7200.0, Language::Chinese), "2 小时前");
        assert_eq!(ago(0.0, 86400.0, Language::Chinese), "1 天前");
        assert_eq!(ago(0.0, 2.2 * 86400.0, Language::Chinese), "2 天前");
        // Past 14 days the date stands in, whatever the printer's zone.
        let (y, mo, day, _, _) = local_time(0.0);
        assert_eq!(ago(0.0, 20.0 * 86400.0, Language::Chinese), format!("{y}/{mo:02}/{day:02}"));
    }

    #[test]
    fn names_and_weights() {
        assert_eq!(display_name("sub/planter_ribbed.gcode"), "planter_ribbed");
        assert_eq!(display_name("a.gcode.3mf"), "a");
        assert_eq!(display_name("notes.txt"), "notes.txt");
        assert_eq!(weight(412.4, Language::English), "412 g");
        assert_eq!(weight(1000.0, Language::English), "1 kg");
        assert_eq!(weight(1250.0, Language::English), "1.2 kg");
        assert_eq!(weight(412.4, Language::Russian), "412 г");
        assert_eq!(weight(412.4, Language::Chinese), "412 g");
        assert_eq!(weight(1000.0, Language::Chinese), "1 kg");
        assert_eq!(weight(1250.0, Language::Chinese), "1.2 kg");
    }
}
