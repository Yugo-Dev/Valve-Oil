//! The printer's Wi-Fi from the status service (`GET api/wifi`, `POST api/wifi-scan`, `POST api/wifi-join`,
//! `POST api/wifi-power`), read as
//! VO UI's `components/settings/wifi.ts` reads it: a body it doesn't understand is no answer, and a network without a
//! name is left out.

use super::i18n::Language;
use super::vo_status::{blockers, Blocker};
use serde_json::Value;

/// How often the screen asks again while a scan or a join runs.
pub const POLL_SECS: f64 = 2.0;
/// The longest password the keyboard takes, as VO UI's field.
pub const MAX_PASSWORD: usize = 128;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Link {
    pub present: bool,
    pub up: bool,
    pub address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Network {
    pub ssid: String,
    /// MHz.
    pub frequency: Option<i64>,
    /// dBm.
    pub signal: Option<i64>,
    /// `open`, `wep`, `wpa`, or `enterprise`.
    pub security: Option<String>,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Join {
    /// `idle`, `joining`, `joined`, or `failed`.
    pub state: String,
    pub ssid: Option<String>,
    pub finished_at: Option<String>,
    pub outcome: Option<String>,
    pub error: Option<String>,
    pub address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub adapter: bool,
    /// QIDI's Wi-Fi switch: None without an adapter, when it couldn't be read, or from an older service.
    pub enabled: Option<bool>,
    pub wifi: Link,
    pub ethernet: Link,
    /// `idle`, `scanning`, `done`, or `failed`.
    pub scan_state: String,
    pub scan_error: Option<String>,
    pub current: Option<Network>,
    pub networks: Vec<Network>,
    pub join: Join,
    pub scan_allowed: bool,
    pub blocked_by: Vec<Blocker>,
}

fn opt_text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(String::from)
}

fn link(v: &Value) -> Link {
    Link {
        present: v["present"] == Value::Bool(true),
        up: v["up"] == Value::Bool(true),
        address: opt_text(&v["address"]),
    }
}

fn network(v: &Value) -> Option<Network> {
    let ssid = opt_text(&v["ssid"])?;
    Some(Network {
        ssid,
        frequency: v["frequency"].as_i64(),
        signal: v["signal"].as_i64(),
        security: v["security"].as_str().filter(|s| ["open", "wep", "wpa", "enterprise"].contains(s)).map(String::from),
        current: v["current"] == Value::Bool(true),
    })
}

fn one_of(v: &Value, choices: &[&str], fallback: &str) -> String {
    v.as_str().filter(|s| choices.contains(s)).unwrap_or(fallback).to_string()
}

/// The service's Wi-Fi body, or None when it isn't one.
pub fn parse(v: &Value) -> Option<Wifi> {
    let adapter = v["adapter"].as_bool()?;
    let scan = &v["scan"];
    if !scan.is_object() {
        return None;
    }
    let join = &v["join"];
    Some(Wifi {
        adapter,
        enabled: v["enabled"].as_bool(),
        wifi: link(&v["wifi"]),
        ethernet: link(&v["ethernet"]),
        scan_state: one_of(&scan["state"], &["idle", "scanning", "done", "failed"], "idle"),
        scan_error: opt_text(&scan["error"]),
        current: network(&scan["current"]),
        networks: scan["networks"].as_array().into_iter().flatten().filter_map(network).collect(),
        join: Join {
            state: one_of(&join["state"], &["idle", "joining", "joined", "failed"], "idle"),
            ssid: opt_text(&join["ssid"]),
            finished_at: opt_text(&join["finished_at"]),
            outcome: join["outcome"]
                .as_str()
                .filter(|s| ["joined", "wrong_password", "not_found", "timed_out", "no_address", "failed"].contains(s))
                .map(String::from),
            error: opt_text(&join["error"]),
            address: opt_text(&join["address"]),
        },
        scan_allowed: v["scan_allowed"] == Value::Bool(true),
        blocked_by: blockers(&v["blocked_by"]),
    })
}

/// The printer is on a network over Ethernet.
pub fn ethernet_connected(w: &Wifi) -> bool {
    w.ethernet.present && w.ethernet.up && w.ethernet.address.is_some()
}

/// Whether the Wi-Fi switch shows, as in VO UI. It turns Wi-Fi off only while the printer is on
/// Ethernet, so it never leaves the network, and turning it on whenever it's off.
pub fn show_switch(w: &Wifi) -> bool {
    w.adapter && w.enabled.is_some() && (w.enabled == Some(false) || ethernet_connected(w))
}

/// Signal bars, 0 to 4, from a level in dBm.
pub fn bars(signal: Option<i64>) -> u8 {
    match signal {
        None => 0,
        Some(s) if s >= -55 => 4,
        Some(s) if s >= -65 => 3,
        Some(s) if s >= -75 => 2,
        Some(s) if s >= -85 => 1,
        _ => 0,
    }
}

/// "2.4 GHz", "5 GHz", or "6 GHz".
pub fn band(frequency: Option<i64>) -> Option<&'static str> {
    Some(match frequency? {
        f if f < 3000 => "2.4 GHz",
        f if f < 5925 => "5 GHz",
        _ => "6 GHz",
    })
}

/// Whether the screen joins the network: not the one the printer is on, and open or WPA, as VO UI's `joinable`.
pub fn joinable(n: &Network) -> bool {
    !n.current && matches!(n.security.as_deref(), Some("open") | Some("wpa"))
}

/// Why a WPA password can't be one (VO UI's `wifiPasswordProblem`), in VO UI's words.
pub fn password_problem(password: &str, language: Language) -> Option<&'static str> {
    if password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = password.chars().count();
    if !(8..=63).contains(&n) {
        return Some(match language {
            Language::Hungarian => "A Wi-Fi-jelszó 8–63 karakter lehet.",
            Language::English => "A Wi-Fi password has 8 to 63 characters.",
            Language::Russian => "Пароль Wi-Fi должен содержать от 8 до 63 символов.",
            Language::Chinese => "Wi-Fi 密码长度为 8 到 63 个字符。",
            Language::Japanese => "Wi-Fi のパスワードは 8〜63 文字です。",
        });
    }
    if !password.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Some(match language {
            Language::Hungarian => "A jelszó ékezet nélküli betűket, számokat, szóközt és jeleket tartalmazhat.",
            Language::English => "A Wi-Fi password has only letters without accents, digits, spaces, and symbols.",
            Language::Russian => "Пароль Wi-Fi может содержать только латинские буквы, цифры, пробелы и символы.",
            Language::Chinese => "Wi-Fi 密码仅包含不带重音的字母、数字、空格和符号。",
            Language::Japanese => {
                "Wi-Fi のパスワードに使えるのは、アクセント記号のない英字、数字、スペース、記号だけです。"
            }
        });
    }
    None
}

/// Why Wi-Fi can't be scanned, joined, or turned on or off now, in VO UI's words.
pub fn blocked_text(blocked_by: &[Blocker], language: Language) -> String {
    blocked_by
        .iter()
        .map(|b| match (language, b.code.as_str()) {
            (Language::Hungarian, "scan_running") => "Keresés folyamatban.".to_string(),
            (Language::English, "scan_running") => "A scan is running.".to_string(),
            (Language::Russian, "scan_running") => "Идёт поиск сетей.".to_string(),
            (Language::Hungarian, "join_running") => "Kapcsolódás folyamatban.".to_string(),
            (Language::English, "join_running") => "A network is being joined.".to_string(),
            (Language::Russian, "join_running") => "Выполняется подключение к сети.".to_string(),
            (Language::Hungarian, "no_wifi_adapter") => "Nincs Wi-Fi-adapter a gépben.".to_string(),
            (Language::English, "no_wifi_adapter") => "This printer has no Wi-Fi adapter.".to_string(),
            (Language::Russian, "no_wifi_adapter") => "В принтере нет адаптера Wi-Fi.".to_string(),
            (Language::Hungarian, "switch_running") => "A Wi-Fi be- vagy kikapcsolása folyamatban.".to_string(),
            (Language::English, "switch_running") => "Wi-Fi is being turned on or off.".to_string(),
            (Language::Russian, "switch_running") => "Wi-Fi включается или выключается.".to_string(),
            (Language::Hungarian, "printing") => {
                "Nyomtatás folyik vagy szünetel. A Wi-Fi a nyomtatás végéig nem módosítható.".to_string()
            }
            (Language::English, "printing") => {
                "A print is running or paused. Wi-Fi can't be changed until it finishes.".to_string()
            }
            (Language::Russian, "printing") => {
                "Идёт печать или она на паузе. Wi-Fi можно будет изменить после её завершения.".to_string()
            }
            (Language::Hungarian, "printer_state_unknown") => {
                "A Wi-Fi módosításához várd meg a Klipper nyomtatási állapotjelzését.".to_string()
            }
            (Language::English, "printer_state_unknown") => {
                "Klipper hasn't said whether a print is running. Wi-Fi can be changed once it does.".to_string()
            }
            (Language::Russian, "printer_state_unknown") => {
                "Klipper не сообщил, идёт ли печать. Wi-Fi можно будет изменить, когда он сообщит.".to_string()
            }
            (Language::Hungarian, _) => format!("A Wi-Fi most nem módosítható. {}.", b.message),
            (Language::English, _) => format!("Wi-Fi can't be changed now: {}.", b.message),
            (Language::Russian, _) => format!("Wi-Fi сейчас нельзя изменить: {}.", b.message),
            (Language::Chinese, "scan_running") => "正在扫描。".to_string(),
            (Language::Japanese, "scan_running") => "スキャン中です。".to_string(),
            (Language::Chinese, "join_running") => "正在加入网络。".to_string(),
            (Language::Japanese, "join_running") => "ネットワークに接続中です。".to_string(),
            (Language::Chinese, "no_wifi_adapter") => "此打印机没有 Wi-Fi 适配器。".to_string(),
            (Language::Japanese, "no_wifi_adapter") => "このプリンターには Wi-Fi アダプターがありません。".to_string(),
            (Language::Chinese, "switch_running") => "正在开启或关闭 Wi-Fi。".to_string(),
            (Language::Japanese, "switch_running") => "Wi-Fi をオンまたはオフにしています。".to_string(),
            (Language::Chinese, "printing") => "打印正在进行或已暂停。打印完成前无法更改 Wi-Fi。".to_string(),
            (Language::Japanese, "printing") => {
                "印刷を実行中か一時停止中です。印刷が終わるまで Wi-Fi は変更できません。".to_string()
            }
            (Language::Chinese, "printer_state_unknown") => {
                "Klipper 尚未说明打印任务是否正在运行。确认后即可更改 Wi-Fi。".to_string()
            }
            (Language::Japanese, "printer_state_unknown") => {
                "印刷を実行中かどうか Klipper がまだ報告していません。確認できれば Wi-Fi を変更できます。".to_string()
            }
            (Language::Chinese, _) => format!("现在无法更改 Wi-Fi：{}。", b.message),
            (Language::Japanese, _) => format!("現在 Wi-Fi は変更できません：{}。", b.message),
        })
        .collect::<Vec<_>>()
        .join(if matches!(language, Language::Chinese | Language::Japanese) { "" } else { " " })
}

/// A finished join's outcome, in VO UI's words, and whether it worked.
pub fn join_outcome(j: &Join, language: Language) -> (String, bool) {
    let ssid = j.ssid.as_deref().unwrap_or("");
    if j.state == "joined" {
        return match (language, &j.address) {
            (Language::Hungarian, Some(a)) => (format!("Csatlakozva · {ssid}. A gép címe {a}."), true),
            (Language::English, Some(a)) => (format!("Joined {ssid}. The printer's address there is {a}."), true),
            (Language::Russian, Some(a)) => (format!("Подключено к {ssid}. Адрес принтера в этой сети: {a}."), true),
            (Language::Hungarian, None) => (format!("Kapcsolódva · {ssid}."), true),
            (Language::English, None) => (format!("Joined {ssid}."), true),
            (Language::Russian, None) => (format!("Подключено к {ssid}."), true),
            (Language::Chinese, Some(a)) => (format!("已加入 {ssid}。打印机在该网络上的地址为 {a}。"), true),
            (Language::Japanese, Some(a)) => {
                (format!("{ssid} に接続しました。このネットワークでのプリンターのアドレスは {a} です。"), true)
            }
            (Language::Chinese, None) => (format!("已加入 {ssid}。"), true),
            (Language::Japanese, None) => (format!("{ssid} に接続しました。"), true),
        };
    }
    let text = match (language, j.outcome.as_deref()) {
        (Language::Hungarian, Some("wrong_password")) => {
            format!("A(z) {ssid} nem fogadta el a jelszót. A korábbi hálózat maradt.")
        }
        (Language::English, Some("wrong_password")) => {
            format!("{ssid} didn't accept the password. The printer stayed on its network.")
        }
        (Language::Russian, Some("wrong_password")) => {
            format!("Сеть {ssid} не приняла пароль. Принтер остался в прежней сети.")
        }
        (Language::Hungarian, Some("not_found")) => {
            format!("A(z) {ssid} nem található. A korábbi hálózat maradt.")
        }
        (Language::English, Some("not_found")) => {
            format!("The printer couldn't find {ssid}. It stayed on its network.")
        }
        (Language::Russian, Some("not_found")) => format!("Принтер не нашёл сеть {ssid} и остался в прежней сети."),
        (Language::Hungarian, Some("timed_out")) => {
            format!("A(z) {ssid} csatlakozási ideje lejárt. A korábbi hálózat maradt.")
        }
        (Language::English, Some("timed_out")) => {
            format!("The printer didn't connect to {ssid} in time. It stayed on its network.")
        }
        (Language::Russian, Some("timed_out")) => {
            format!("Принтер не успел подключиться к {ssid} и остался в прежней сети.")
        }
        (Language::Hungarian, Some("no_address")) => {
            format!("A(z) {ssid} nem adott IP-címet. A korábbi hálózat maradt.")
        }
        (Language::English, Some("no_address")) => {
            format!("{ssid} didn't give the printer an address. It stayed on its network.")
        }
        (Language::Russian, Some("no_address")) => {
            format!("Сеть {ssid} не выдала принтеру адрес. Принтер остался в прежней сети.")
        }
        (Language::Chinese, Some("wrong_password")) => {
            format!("{ssid} 不接受该密码。打印机留在原网络。")
        }
        (Language::Japanese, Some("wrong_password")) => {
            format!("{ssid} でパスワードが受け付けられませんでした。プリンターは元のネットワークのままです。")
        }
        (Language::Chinese, Some("not_found")) => format!("打印机找不到 {ssid}。打印机留在原网络。"),
        (Language::Japanese, Some("not_found")) => {
            format!("プリンターは {ssid} を見つけられませんでした。プリンターは元のネットワークのままです。")
        }
        (Language::Chinese, Some("timed_out")) => {
            format!("打印机未能及时连接到 {ssid}。打印机留在原网络。")
        }
        (Language::Japanese, Some("timed_out")) => {
            format!("プリンターは時間内に {ssid} に接続できませんでした。プリンターは元のネットワークのままです。")
        }
        (Language::Chinese, Some("no_address")) => {
            format!("{ssid} 没有给打印机分配地址。打印机留在原网络。")
        }
        (Language::Japanese, Some("no_address")) => {
            format!(
                "{ssid} からプリンターにアドレスが割り当てられませんでした。プリンターは元のネットワークのままです。"
            )
        }
        (Language::Hungarian, _) => {
            format!("Sikertelen kapcsolódás ({ssid}). {}", j.error.as_deref().unwrap_or("")).trim_end().to_string()
        }
        (Language::English, _) => {
            format!("{ssid} wasn't joined. {}", j.error.as_deref().unwrap_or("")).trim_end().to_string()
        }
        (Language::Russian, _) => {
            format!("Не удалось подключиться к {ssid}. {}", j.error.as_deref().unwrap_or("")).trim_end().to_string()
        }
        (Language::Chinese, _) => {
            format!("未能加入 {ssid}。{}", j.error.as_deref().unwrap_or("")).trim_end().to_string()
        }
        (Language::Japanese, _) => {
            format!("{ssid} に接続できませんでした。{}", j.error.as_deref().unwrap_or("")).trim_end().to_string()
        }
    };
    (text, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_body() {
        let w = parse(&json!({
            "adapter": true,
            "wifi": {"present": true, "up": true, "address": "192.168.1.166"},
            "ethernet": {"present": false},
            "scan": {"state": "done", "current": {"ssid": "Workshop", "frequency": 5180, "signal": -50, "security": "wpa"},
                     "networks": [{"ssid": "Workshop", "frequency": 5180, "signal": -50, "security": "wpa", "current": true},
                                  {"ssid": "", "signal": -40}, {"ssid": "Guest", "frequency": 2412, "signal": -70, "security": "open"}]},
            "join": {"state": "idle"},
            "scan_allowed": true, "blocked_by": [],
        }))
        .unwrap();
        assert_eq!(w.networks.len(), 2);
        assert_eq!(band(w.networks[0].frequency), Some("5 GHz"));
        assert_eq!(bars(w.networks[1].signal), 2);
        assert!(!joinable(&w.networks[0]));
        assert!(joinable(&w.networks[1]));
        assert!(parse(&json!({"adapter": true})).is_none());
        // An older service sends no switch: it isn't shown.
        assert_eq!(w.enabled, None);
        assert!(!show_switch(&w));
    }

    #[test]
    fn the_switch_turns_wifi_off_only_on_ethernet() {
        let body = |enabled: Value, ethernet: Value| {
            parse(&json!({"adapter": true, "enabled": enabled, "ethernet": ethernet, "scan": {"state": "idle"}}))
                .unwrap()
        };
        let cable = json!({"present": true, "up": true, "address": "10.1.2.3"});
        let none = json!({"present": true, "up": false, "address": null});
        assert!(show_switch(&body(json!(true), cable.clone())));
        assert!(!show_switch(&body(json!(true), none.clone())));
        assert!(!show_switch(&body(json!(true), json!({"present": true, "up": true, "address": null}))));
        assert!(show_switch(&body(json!(false), none.clone())));
        assert!(show_switch(&body(json!(false), cable.clone())));
        assert!(!show_switch(&body(json!(null), cable.clone())));
        let mut no_adapter = body(json!(false), cable);
        no_adapter.adapter = false;
        assert!(!show_switch(&no_adapter));
    }

    #[test]
    fn blockers_say_wifi_cant_be_changed() {
        let b = |code: &str| Blocker { code: code.into(), message: "the reason".into() };
        assert_eq!(blocked_text(&[b("switch_running")], Language::English), "Wi-Fi is being turned on or off.");
        assert_eq!(
            blocked_text(&[b("printing")], Language::English),
            "A print is running or paused. Wi-Fi can't be changed until it finishes."
        );
        assert_eq!(blocked_text(&[b("odd")], Language::English), "Wi-Fi can't be changed now: the reason.");
        assert_eq!(blocked_text(&[b("odd")], Language::Russian), "Wi-Fi сейчас нельзя изменить: the reason.");
        assert_eq!(blocked_text(&[b("switch_running")], Language::Chinese), "正在开启或关闭 Wi-Fi。");
        assert_eq!(blocked_text(&[b("odd")], Language::Chinese), "现在无法更改 Wi-Fi：the reason。");
    }

    #[test]
    fn passwords() {
        assert!(password_problem("short", Language::English).is_some());
        assert!(password_problem("long enough", Language::English).is_none());
        assert!(password_problem(&"a".repeat(64), Language::English).is_none());
        assert!(password_problem(&"z".repeat(64), Language::English).is_some());
        assert!(password_problem("pässword1", Language::Russian).is_some());
        assert_eq!(password_problem("short", Language::Chinese), Some("Wi-Fi 密码长度为 8 到 63 个字符。"));
        assert_eq!(
            password_problem("pässword1", Language::Chinese),
            Some("Wi-Fi 密码仅包含不带重音的字母、数字、空格和符号。")
        );
    }
}
