//! 設定（アプリのフォルダの settings.json）。値はここで範囲と一覧を確かめてから使う。

use crate::store::{clamp_opacity, write_atomic, COLORS, MIN_HEIGHT, MIN_WIDTH};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// 新しい付箋の出る位置
pub const POSITIONS: [&str; 4] = ["cascade", "cursor", "center", "top-right"];
/// 選べるフォント（画面側で CSS のフォント名に直す）
pub const FONTS: [&str; 6] = ["system", "meiryo", "yu-gothic", "biz-ud", "ms-gothic", "consolas"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub color: String,
    pub opacity: f64,
    pub width: f64,
    pub height: f64,
    pub on_top: bool,
    pub position: String,
    pub font: String,
    pub font_size: f64,
    pub key_new: String,
    pub key_toggle: String,
    pub taskbar: bool,
    /// 保存場所のフォルダにある .md を、付箋として開く（別の端末と同期するとき用）
    pub adopt: bool,
    /// AI から使う：off（使わない）・own（AI が作った付箋だけ）・all（すべての付箋）
    pub ai: String,
    /// AI が、頼まれなくても付箋を貼ってよい
    pub ai_auto: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            color: "yellow".into(),
            opacity: 1.0,
            width: 300.0,
            height: 300.0,
            on_top: false,
            position: "cascade".into(),
            font: "system".into(),
            font_size: 14.0,
            key_new: "Ctrl+Alt+N".into(),
            key_toggle: "Ctrl+Alt+H".into(),
            taskbar: true,
            adopt: false,
            ai: "off".into(),
            ai_auto: false,
        }
    }
}

/// 押したキーの書き方（Ctrl+Alt+N など）として使えるか。修飾キーは2つ以上で Ctrl か Alt を必ず含み、本体のキーは1つ。
/// 修飾キー1つ（Ctrl+C・Alt+F4 など）は、ほかのアプリの操作を奪うので受け付けない
pub fn valid_key(s: &str) -> bool {
    let parts: Vec<&str> = s.split('+').collect();
    if parts.len() < 3 || parts.len() > 4 || s.len() > 40 {
        return false;
    }
    let (mods, key) = parts.split_at(parts.len() - 1);
    let mut seen = Vec::new();
    for m in mods {
        if !matches!(*m, "Ctrl" | "Alt" | "Shift" | "Win") || seen.contains(m) {
            return false;
        }
        seen.push(*m);
    }
    if !seen.iter().any(|m| *m == "Ctrl" || *m == "Alt") {
        return false;
    }
    let k = key[0];
    (k.len() == 1 && k.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        || (k.starts_with('F') && k[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)))
        || matches!(k, "Space" | "Enter" | "Up" | "Down" | "Left" | "Right")
}

/// global-shortcut が読める形に直す（Win → Super）
pub fn to_accelerator(s: &str) -> String {
    s.replace("Win", "Super")
}

impl Settings {
    /// 範囲の外・一覧にない値を直す（壊れた settings.json・前の版から読んだときも使う）
    pub fn sanitized(mut self) -> Self {
        let d = Settings::default();
        if !COLORS.contains(&self.color.as_str()) {
            self.color = d.color.clone();
        }
        self.opacity = clamp_opacity(self.opacity);
        self.width = if self.width.is_finite() { self.width.clamp(MIN_WIDTH, 1200.0).round() } else { d.width };
        self.height = if self.height.is_finite() { self.height.clamp(MIN_HEIGHT, 1200.0).round() } else { d.height };
        if !POSITIONS.contains(&self.position.as_str()) {
            self.position = d.position.clone();
        }
        if !FONTS.contains(&self.font.as_str()) {
            self.font = d.font.clone();
        }
        self.font_size = if self.font_size.is_finite() { self.font_size.clamp(10.0, 28.0).round() } else { d.font_size };
        if !matches!(self.ai.as_str(), "off" | "own" | "all") {
            self.ai = d.ai.clone();
        }
        if !valid_key(&self.key_new) {
            self.key_new = d.key_new.clone();
        }
        if !valid_key(&self.key_toggle) || self.key_toggle == self.key_new {
            self.key_toggle = if self.key_new == d.key_toggle { d.key_new.clone() } else { d.key_toggle.clone() };
        }
        self
    }

    /// 読む（ない・壊れているときは既定。壊れたものは別名で残す）
    pub fn load(app_dir: &Path) -> Self {
        let path = app_dir.join("settings.json");
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes) {
                Ok(s) => s.sanitized(),
                Err(_) => {
                    let _ = fs::rename(&path, app_dir.join(format!("settings.broken-{}.json", crate::store::now_secs())));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self, app_dir: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&app_dir.join("settings.json"), &json).map_err(|e| e.to_string())
    }
}

/// 新しい付箋の左上の位置（論理 px）。area は画面の使える範囲（x, y, 幅, 高さ）。
/// cursor はマウスの位置、prev は前の付箋の左上。画面の外にはみ出さないように収める
pub fn place(
    position: &str,
    size: (f64, f64),
    area: (f64, f64, f64, f64),
    cursor: Option<(f64, f64)>,
    prev: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    let (ax, ay, aw, ah) = area;
    let (w, h) = size;
    let p = match position {
        "cursor" => cursor.map(|(x, y)| (x - 20.0, y - 20.0)),
        "center" => Some((ax + (aw - w) / 2.0, ay + (ah - h) / 2.0)),
        "top-right" => Some((ax + aw - w - 24.0, ay + 24.0)),
        _ => prev.map(|(x, y)| (x + 30.0, y + 30.0)),
    }?;
    let x = p.0.min(ax + aw - w).max(ax);
    let y = p.1.min(ay + ah - h).max(ay);
    Some((x.round(), y.round()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn キーの書き方() {
        assert!(valid_key("Ctrl+Alt+N"));
        assert!(valid_key("Ctrl+Shift+F5"));
        assert!(valid_key("Alt+Win+7"));
        assert!(!valid_key("N"));
        assert!(!valid_key("Shift+N"));
        assert!(!valid_key("Ctrl+C"));
        assert!(!valid_key("Alt+F4"));
        assert!(!valid_key("Shift+Win+N"));
        assert!(!valid_key("Ctrl+Ctrl+N"));
        assert!(!valid_key("Ctrl+Alt+n"));
        assert!(!valid_key("Ctrl+Alt+F13"));
        assert!(!valid_key("Ctrl+Alt+NN"));
        assert_eq!(to_accelerator("Ctrl+Win+N"), "Ctrl+Super+N");
    }

    #[test]
    fn 変な値は既定や範囲に直す() {
        let s = Settings {
            color: "red".into(),
            opacity: 0.0,
            width: 10.0,
            height: f64::NAN,
            position: "x".into(),
            font: "comic".into(),
            font_size: 99.0,
            key_new: "N".into(),
            key_toggle: "Ctrl+Alt+N".into(),
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.color, "yellow");
        assert_eq!(s.opacity, 0.3);
        assert_eq!((s.width, s.height), (MIN_WIDTH, 300.0));
        assert_eq!((s.position.as_str(), s.font.as_str(), s.font_size), ("cascade", "system", 28.0));
        assert_eq!((s.key_new.as_str(), s.key_toggle.as_str()), ("Ctrl+Alt+N", "Ctrl+Alt+H"));
    }

    #[test]
    fn 保存して読み直す_壊れていたら既定() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { color: "black".into(), position: "center".into(), ..Settings::default() };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        fs::write(dir.path().join("settings.json"), "{壊").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        // 前の版にない項目は既定で埋める
        fs::write(dir.path().join("settings.json"), r#"{"color":"pink"}"#).unwrap();
        let p = Settings::load(dir.path());
        assert_eq!((p.color.as_str(), p.font_size), ("pink", 14.0));
    }

    #[test]
    fn 出る位置は画面の中に収める() {
        let area = (0.0, 0.0, 1000.0, 800.0);
        assert_eq!(place("center", (300.0, 200.0), area, None, None), Some((350.0, 300.0)));
        assert_eq!(place("top-right", (300.0, 200.0), area, None, None), Some((676.0, 24.0)));
        assert_eq!(place("cursor", (300.0, 200.0), area, Some((990.0, 790.0)), None), Some((700.0, 600.0)));
        assert_eq!(place("cursor", (300.0, 200.0), area, None, None), None);
        assert_eq!(place("cascade", (300.0, 200.0), area, None, Some((100.0, 100.0))), Some((130.0, 130.0)));
        assert_eq!(place("cascade", (300.0, 200.0), area, None, None), None);
        // 2枚目の画面（左にある）でも、その画面の中
        assert_eq!(place("center", (300.0, 200.0), (-1000.0, 0.0, 1000.0, 800.0), None, None), Some((-650.0, 300.0)));
    }
}
