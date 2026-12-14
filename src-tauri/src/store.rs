//! 付箋の保存。
//! - 付箋の中身：保存場所のフォルダ（既定は `<アプリのフォルダ>\notes`）に、1枚 = 題名の名前の `.md`。
//!   保存場所には付箋の md だけを置く（ほかの道具でもそのまま読めるように）。
//! - 窓の情報（位置・大きさ・色・最前面・不透明度・文字の大きさ）と保存場所：アプリのフォルダの `notes.json`。
//! - 消した付箋：アプリのフォルダの `trash`。
//! 書き込みは一時ファイルに書いてから置き換える（途中で落ちても壊れたファイルを残さない）。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const COLORS: [&str; 6] = ["yellow", "green", "pink", "blue", "gray", "black"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NoteMeta {
    pub id: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: f64,
    pub height: f64,
    pub color: String,
    pub on_top: bool,
    /// 不透明度（1.0＝透けない）。前の版の notes.json にはないので、ないときは 1.0
    #[serde(default = "full_opacity")]
    pub opacity: f64,
    /// 保存場所の中のファイル名（例：今日のメモ.md）。前の版にはないので、ないときは `<id>.md`
    #[serde(default)]
    pub file: String,
    /// 付箋ごとの文字の大きさ（px）。None は設定の大きさ
    #[serde(default)]
    pub font_size: Option<f64>,
    /// タイトル欄の文字（空なら、ファイル名は本文の1行目から付ける）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// 貼ってあるボードの id（貼っていなければ None）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// ファイル名を変えている途中の、前の名前（途中で落ちたとき、開き直しで元の名前を探すため）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_file: Option<String>,
    /// AI が作った付箋
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// AI が最後に書いた中身の指紋（同じなら、AI が直すときに控えを取らない）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_wrote: Option<String>,
}

fn full_opacity() -> f64 {
    1.0
}

/// 付箋の大きさの下限。幅はバーの部品（＋・色6つ・◐・📌・🗑・✕）が収まり、つかんで動かせる空きが残る幅
pub const MIN_WIDTH: f64 = 280.0;
pub const MIN_HEIGHT: f64 = 120.0;

/// 不透明度の下限（これより薄いと付箋を見失いやすい）
pub const MIN_OPACITY: f64 = 0.3;

/// 不透明度を 0.3〜1.0 に収め、1% 刻みにそろえる。数でないものは 1.0
pub fn clamp_opacity(v: f64) -> f64 {
    if v.is_finite() { (v.clamp(MIN_OPACITY, 1.0) * 100.0).round() / 100.0 } else { 1.0 }
}

/// 付箋ごとの文字の大きさ（8〜40px、0.5 刻み）
pub fn clamp_font_size(v: f64) -> Option<f64> {
    v.is_finite().then(|| (v.clamp(8.0, 40.0) * 2.0).round() / 2.0)
}

impl NoteMeta {
    pub fn new(id: &str) -> Self {
        NoteMeta {
            id: id.to_string(),
            x: None,
            y: None,
            width: 300.0,
            height: 300.0,
            color: "yellow".into(),
            on_top: false,
            opacity: 1.0,
            file: String::new(),
            font_size: None,
            title: String::new(),
            board: None,
            prev_file: None,
            ai: false,
            ai_wrote: None,
        }
    }
}

/// ボード（付箋を貼る台紙）の大きさの下限。幅はバーの部品が収まる幅
pub const BOARD_MIN_WIDTH: f64 = 280.0;
pub const BOARD_MIN_HEIGHT: f64 = 160.0;
/// たたんだときの高さ（上のバーだけ）
pub const BOARD_FOLDED_HEIGHT: f64 = 34.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BoardMeta {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: f64,
    /// 開いているときの高さ（たたんでいても変えない）
    pub height: f64,
    pub color: String,
    #[serde(default)]
    pub on_top: bool,
    #[serde(default)]
    pub folded: bool,
}

impl BoardMeta {
    pub fn new(id: &str) -> Self {
        BoardMeta {
            id: id.to_string(),
            title: String::new(),
            x: None,
            y: None,
            width: 720.0,
            height: 480.0,
            color: "gray".into(),
            on_top: false,
            folded: false,
        }
    }

    fn tidy(&mut self) {
        let finite = |v: f64, min: f64, d: f64| if v.is_finite() { v.max(min) } else { d };
        self.width = finite(self.width, BOARD_MIN_WIDTH, 720.0);
        self.height = finite(self.height, BOARD_MIN_HEIGHT, 480.0);
        self.title = clean_title(&self.title);
        if !COLORS.contains(&self.color.as_str()) {
            self.color = "gray".into();
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    /// 保存場所。None は既定（`<アプリのフォルダ>\notes`）
    #[serde(default)]
    notes_dir: Option<PathBuf>,
    notes: Vec<NoteMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    boards: Vec<BoardMeta>,
}

/// trash の1件
#[derive(Debug, Clone, Serialize)]
pub struct TrashItem {
    /// trash の中のファイル名（戻すときに使う）
    pub name: String,
    /// タイトル欄に入っていた文字（なければ空）
    pub title: String,
    /// 中身の先頭（題名を出すため。最大 200 文字）
    pub head: String,
    /// 消した時刻（秒）
    pub deleted: u64,
}

pub struct Store {
    app_dir: PathBuf,
    notes_dir: Option<PathBuf>,
    notes: Vec<NoteMeta>,
    boards: Vec<BoardMeta>,
    /// 位置・大きさを変えたがまだ notes.json に書いていない（動かしている間は書かずにまとめる）
    dirty: bool,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// id は英小文字・数字・ハイフンだけ（1〜64文字）。ウィンドウの名前に使うため。
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 保存場所の中のファイル名として使ってよいか（フォルダの外を指さない・md である）
pub fn valid_file_name(name: &str) -> bool {
    name.len() <= 255
        && name.to_ascii_lowercase().ends_with(".md")
        && name.len() > 3
        && !name.starts_with('.')
        && !is_reserved(name)
        && !name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Windows の予約名か（最初の「.」より前が CON などなら、拡張子があっても予約名として扱われる）
fn is_reserved(name: &str) -> bool {
    let head = name.split('.').next().unwrap_or("").trim_end();
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(head))
}

/// 題名からファイル名の本体（拡張子なし）を作る。使えない文字を外し、50 文字までに切る。空なら「付箋」
pub fn stem_from_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = collapsed.chars().take(50).collect();
    // 末尾の点と空白は Windows で消されるので外す。先頭の点は隠しファイルになるので外す
    s = s.trim_end_matches(['.', ' ']).trim_start_matches(['.', ' ']).to_string();
    if s.is_empty() {
        s = "付箋".into();
    }
    if is_reserved(&s) {
        s = format!("_{s}");
    }
    s
}

/// タイトル欄の文字を整える（改行などを外し、空白をまとめ、80 文字までに切る）
pub fn clean_title(title: &str) -> String {
    let t: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

/// ファイル名の本体と中身から、タイトル欄に入っていた文字を推し量る（本文の1行目から付いた名前なら空）
fn title_from_stem(stem: &str, content: &str) -> String {
    // 同じ名前を避けるための「 (2)」は外す
    let base = match stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
        Some((b, n)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => b,
        _ => stem,
    };
    let legacy = base.len() > 10 && base.starts_with('n') && base[1..].bytes().all(|c| c.is_ascii_digit());
    let auto = stem_from_title(&title_of(content));
    if base == "付箋" || legacy || base == auto || stem == auto { String::new() } else { base.to_string() }
}

/// trash のファイル名の本体から、消した時刻を外す
fn trash_base(stem: &str) -> &str {
    match stem.rsplit_once('-') {
        Some((b, s)) if s.split(' ').next().is_some_and(|t| t.len() >= 9 && t.bytes().all(|c| c.is_ascii_digit())) => b,
        _ => stem,
    }
}

/// 付箋に貼った画像を置くフォルダ（保存場所の中）
pub const IMAGES: &str = "images";
/// 画像1枚の上限
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;

/// 画像の種類を中身の先頭から見分け、拡張子を返す
fn image_ext(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

/// 画像の縦横の大きさ（先頭の決まった場所から読む）。読めなければ None
fn image_size(data: &[u8]) -> Option<(u32, u32)> {
    let be = |i: usize| Some(u16::from_be_bytes([*data.get(i)?, *data.get(i + 1)?]) as u32);
    let le = |i: usize| Some(u16::from_le_bytes([*data.get(i)?, *data.get(i + 1)?]) as u32);
    let le24 = |i: usize| Some(u32::from_le_bytes([*data.get(i)?, *data.get(i + 1)?, *data.get(i + 2)?, 0]));
    match image_ext(data)? {
        "png" => Some((u32::from_be_bytes(data.get(16..20)?.try_into().ok()?), u32::from_be_bytes(data.get(20..24)?.try_into().ok()?))),
        "gif" => Some((le(6)?, le(8)?)),
        "webp" => match data.get(12..16)? {
            b"VP8 " => Some((le(26)? & 0x3fff, le(28)? & 0x3fff)),
            b"VP8L" => {
                let b = data.get(21..25)?;
                Some((1 + (b[0] as u32 | ((b[1] as u32 & 0x3f) << 8)), 1 + ((b[1] as u32 >> 6) | ((b[2] as u32) << 2) | ((b[3] as u32 & 0x0f) << 10))))
            }
            b"VP8X" => Some((1 + le24(24)?, 1 + le24(27)?)),
            _ => None,
        },
        _ => {
            // JPEG：区切りをたどって、大きさの入った区切り（SOF）を探す
            let mut i = 2;
            loop {
                while *data.get(i)? == 0xff && *data.get(i + 1)? == 0xff {
                    i += 1;
                }
                if *data.get(i)? != 0xff {
                    return None;
                }
                let m = *data.get(i + 1)?;
                if matches!(m, 0xc0..=0xcf) && !matches!(m, 0xc4 | 0xc8 | 0xcc) {
                    return Some((be(i + 7)?, be(i + 5)?));
                }
                if matches!(m, 0xd0..=0xd9 | 0x01) {
                    i += 2;
                } else {
                    i += 2 + be(i + 2)? as usize;
                }
            }
        }
    }
}

/// 画像の大きさの上限（開くと画面の処理が落ちるほど大きい画像を断る）
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 50_000_000;

/// 貼ってよい画像か（種類と縦横の大きさ）
fn check_image(data: &[u8]) -> Result<&'static str, String> {
    let ext = image_ext(data).ok_or("使えない画像です（PNG・JPEG・GIF・WebP だけ貼れます）")?;
    let (w, h) = image_size(data).ok_or("画像の大きさを読めません（壊れているかもしれません）")?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > MAX_PIXELS {
        return Err(format!("画像が大きすぎます（{w}×{h}。{MAX_SIDE} 画素四方・5000 万画素まで）"));
    }
    Ok(ext)
}

/// リンク（シンボリックリンク・ジャンクション）か。たどった先が保存場所の外かもしれないので、使わない
pub fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// .md の大きさの上限（同期フォルダに巨大なファイルを置かれても、全部は読まない）
pub const MAX_MD: u64 = 5 * 1024 * 1024;

/// images フォルダの中の画像の名前として使ってよいか（フォルダの外を指さない）
pub fn valid_image_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") && valid_file_name(&format!("{name}.md"))
}

/// 中身に貼ってある画像（`![…](images/名前)`。images の大文字・小文字は問わない）の名前
fn image_refs(content: &str) -> Vec<String> {
    // ASCII だけを小文字にした写しは、元と同じ位置に同じ文字が並ぶ
    let lower = content.to_ascii_lowercase();
    let mark = format!("]({IMAGES}/");
    lower
        .match_indices(&mark)
        .filter_map(|(i, _)| content[i + mark.len()..].split_once(')').map(|(name, _)| name.to_string()))
        .filter(|name| valid_image_name(name))
        .collect()
}

/// 画像を dir（保存場所の images）に置き、名前を返す
pub fn save_image_in(dir: &Path, data: &[u8]) -> Result<String, String> {
    if data.len() > MAX_IMAGE {
        return Err(format!("画像が大きすぎます（{} MB まで）", MAX_IMAGE / 1024 / 1024));
    }
    let ext = check_image(data)?;
    if is_link(dir) {
        return Err("images フォルダがリンクになっているので、使いません".into());
    }
    fs::create_dir_all(dir).map_err(io)?;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let name = (0..).map(|n| format!("fusen-{}.{ext}", ms + n)).find(|n| !dir.join(n).exists()).unwrap_or_default();
    write_atomic(&dir.join(&name), data).map_err(io)?;
    Ok(name)
}

pub fn read_image_in(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !valid_image_name(name) {
        return Err(format!("使えない画像の名前です: {name}"));
    }
    let path = dir.join(name);
    if is_link(dir) || is_link(&path) {
        return Err(format!("リンクになっている画像は開きません: {name}"));
    }
    if fs::metadata(&path).map_err(io)?.len() > MAX_IMAGE as u64 {
        return Err(format!("画像が大きすぎます（{} MB まで）", MAX_IMAGE / 1024 / 1024));
    }
    let data = fs::read(path).map_err(io)?;
    check_image(&data)?;
    Ok(data)
}

/// dir とその下のフォルダにある .md の中身をつなげたもの。1つでも読めない・多すぎるときは None
fn md_texts(dir: &Path) -> Option<String> {
    let mut out = String::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    let mut count = 0;
    while let Some((d, depth)) = stack.pop() {
        for e in fs::read_dir(&d).ok()? {
            let e = e.ok()?;
            let name = e.file_name().to_string_lossy().to_string();
            let kind = e.file_type().ok()?;
            if kind.is_dir() && !name.starts_with('.') && depth < 4 {
                stack.push((e.path(), depth + 1));
            } else if kind.is_file() && name.to_ascii_lowercase().ends_with(".md") {
                count += 1;
                if count > 5000 || e.metadata().ok()?.len() > MAX_MD || out.len() > 200 * 1024 * 1024 {
                    return None;
                }
                out.push_str(&String::from_utf8_lossy(&fs::read(e.path()).ok()?).to_lowercase());
            }
        }
    }
    Some(out)
}

/// `![説明](場所)` を外す
fn strip_images(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((head, tail)) = rest.split_once("![") {
        let Some((_, after)) = tail.split_once("](").and_then(|(_, t)| t.split_once(')')) else { break };
        out.push_str(head);
        rest = after;
    }
    out + rest
}

/// 中身から題名を取る：最初の空でない行から、見出しの # や箇条書きの記号を外したもの
pub fn title_of(content: &str) -> String {
    let line = content.lines().map(|l| strip_images(l).trim().to_string()).find(|l| !l.is_empty()).unwrap_or_default();
    let mut t = line.trim_start_matches('#').trim_start_matches('>').trim();
    for p in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(p) {
            t = rest.trim();
            break;
        }
    }
    t.chars().filter(|c| !matches!(c, '*' | '`' | '_')).collect::<String>().trim().to_string()
}

/// 中身を比べるための形（改行をそろえ、先頭の BOM を外す）
pub fn normalize(text: &str) -> String {
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n")
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // 一時ファイルは元の名前の後ろに .tmp を足す（a.md → a.md.tmp。notes.json と付箋の一時ファイルが重ならない）
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// 写して、ディスクに書き終え、読み直して同じ中身かを確かめる。失敗したら作りかけを消す。
/// 写す先に同じ名前があれば、上書きせずに失敗する
fn copy_verified(src: &Path, dst: &Path) -> std::io::Result<()> {
    let data = fs::read(src)?;
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
    let res = f.write_all(&data).and_then(|_| f.sync_all());
    drop(f);
    let res = res.and_then(|_| {
        if fs::read(dst)? == data { Ok(()) } else { Err(std::io::Error::other("写した中身が元と違います")) }
    });
    if res.is_err() {
        let _ = fs::remove_file(dst);
    }
    res
}

/// 写してから元を消す。元を消せなければ、写したほうを消して失敗にする（2つに増やさない）
fn copy_then_remove(src: &Path, dst: &Path) -> std::io::Result<()> {
    copy_verified(src, dst)?;
    if let Err(e) = fs::remove_file(src) {
        let _ = fs::remove_file(dst);
        return Err(e);
    }
    Ok(())
}

/// ファイルを移す。別のドライブへは名前の変更では移せないので、そのときは写してから元を消す
fn move_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    if fs::rename(src, dst).is_ok() { Ok(()) } else { copy_then_remove(src, dst) }
}

/// 保存場所を変えた結果
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MoveResult {
    /// 移した数
    pub moved: usize,
    /// 移したが、元の場所から消せなかった数
    pub left: usize,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

impl Store {
    /// アプリのフォルダを開く（なければ作る）。
    /// - 前の版の置き方（`notes\notes.json`・`notes\trash`）なら、アプリのフォルダへ移す。
    /// - notes.json が壊れていたら、時刻つきの別名で残して空から始める。
    /// - notes.json が「ない」以外の理由で読めないときは、上書きしないようにエラーで止める。
    pub fn open(app_dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&app_dir)?;
        let default_dir = app_dir.join("notes");
        let index_path = app_dir.join("notes.json");
        // 前の版から：notes\notes.json と notes\trash をアプリのフォルダへ
        let old_index = default_dir.join("notes.json");
        if !index_path.exists() && old_index.is_file() {
            fs::rename(&old_index, &index_path)?;
        }
        let old_trash = default_dir.join("trash");
        if !app_dir.join("trash").exists() && old_trash.is_dir() {
            fs::rename(&old_trash, app_dir.join("trash"))?;
        }

        let mut recover = false;
        let ix = match fs::read(&index_path) {
            Ok(bytes) => match serde_json::from_slice::<Index>(&bytes) {
                Ok(ix) => ix,
                Err(_) => {
                    fs::rename(&index_path, app_dir.join(format!("notes.broken-{}.json", now_secs())))?;
                    recover = true;
                    Index::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                recover = true;
                Index::default()
            }
            Err(e) => return Err(e),
        };
        let mut notes = ix.notes;
        notes.retain(|n| valid_id(&n.id));
        for n in notes.iter_mut() {
            if !COLORS.contains(&n.color.as_str()) {
                n.color = "yellow".into();
            }
            n.opacity = clamp_opacity(n.opacity);
            n.font_size = n.font_size.and_then(clamp_font_size);
            if !valid_file_name(&n.file) {
                n.file = format!("{}.md", n.id);
            }
        }
        let mut boards = ix.boards;
        boards.retain(|b| valid_id(&b.id));
        boards.iter_mut().for_each(BoardMeta::tidy);
        // ないボードに貼ってあることになっている付箋は、はがす
        for n in notes.iter_mut() {
            n.board = n.board.take().filter(|id| boards.iter().any(|b| &b.id == id));
        }
        let mut store = Store { app_dir, notes_dir: ix.notes_dir, notes, boards, dirty: false };
        if store.notes_dir.is_none() {
            fs::create_dir_all(&default_dir)?;
        }
        // ファイル名を変える途中で落ちていたら、ディスクにあるほうの名前を使う
        let dir = store.notes_dir();
        for n in store.notes.iter_mut() {
            if let Some(prev) = n.prev_file.take() {
                if !dir.join(&n.file).exists() && valid_file_name(&prev) && dir.join(&prev).exists() {
                    n.file = prev;
                }
                store.dirty = true;
            }
        }
        // notes.json がない・壊れていたときだけ、既定の保存場所の md を拾い直す。
        // 自分で選んだ保存場所（Obsidian のフォルダなど）の md は付箋にしない
        if recover && store.notes_dir.is_none() {
            let mut extra: Vec<String> = fs::read_dir(&default_dir)?
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| valid_file_name(name))
                .filter(|name| !store.notes.iter().any(|n| n.file.eq_ignore_ascii_case(name)))
                .collect();
            extra.sort();
            for (i, name) in extra.into_iter().enumerate() {
                let stem = &name[..name.len() - 3];
                let id = if valid_id(stem) && store.get(stem).is_none() { stem.to_string() } else { format!("r{}-{i}", now_secs()) };
                let mut m = NoteMeta::new(&id);
                m.title = fs::read_to_string(default_dir.join(&name)).map(|c| title_from_stem(stem, &c)).unwrap_or_default();
                m.file = name;
                store.notes.push(m);
            }
        }
        Ok(store)
    }

    pub fn notes(&self) -> &[NoteMeta] {
        &self.notes
    }

    pub fn get(&self, id: &str) -> Option<&NoteMeta> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn boards(&self) -> &[BoardMeta] {
        &self.boards
    }

    pub fn board(&self, id: &str) -> Option<&BoardMeta> {
        self.boards.iter().find(|b| b.id == id)
    }

    /// 付箋が貼ってあるボード
    pub fn board_of(&self, note: &str) -> Option<&BoardMeta> {
        self.board(self.get(note)?.board.as_deref()?)
    }

    /// ボードに貼ってある付箋の id
    pub fn notes_on(&self, board: &str) -> Vec<String> {
        self.notes.iter().filter(|n| n.board.as_deref() == Some(board)).map(|n| n.id.clone()).collect()
    }

    /// 付箋とボードの並びを変えて notes.json に書く。書けなければ元に戻す
    fn change<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, String>) -> Result<R, String> {
        let before = (self.notes.clone(), self.boards.clone());
        let res = f(self).and_then(|r| self.save_index().map(|_| r));
        if res.is_err() {
            (self.notes, self.boards) = before;
        }
        res
    }

    pub fn create_board(&mut self, mut meta: BoardMeta) -> Result<BoardMeta, String> {
        if !valid_id(&meta.id) || self.board(&meta.id).is_some() {
            return Err(format!("不正な id: {}", meta.id));
        }
        meta.tidy();
        self.change(|s| {
            s.boards.push(meta.clone());
            Ok(meta)
        })
    }

    /// ボードの名前・色などを変える
    pub fn update_board(&mut self, id: &str, f: impl FnOnce(&mut BoardMeta)) -> Result<BoardMeta, String> {
        self.change(|s| {
            let b = s.boards.iter_mut().find(|b| b.id == id).ok_or_else(|| format!("ないボードです: {id}"))?;
            f(b);
            b.tidy();
            Ok(b.clone())
        })
    }

    /// ボードを消す。貼ってあった付箋は消さずにはがし、その id を返す
    pub fn delete_board(&mut self, id: &str) -> Result<Vec<String>, String> {
        self.board(id).ok_or_else(|| format!("ないボードです: {id}"))?;
        let on = self.notes_on(id);
        self.change(|s| {
            s.boards.retain(|b| b.id != id);
            for n in s.notes.iter_mut().filter(|n| n.board.as_deref() == Some(id)) {
                n.board = None;
            }
            Ok(on)
        })
    }

    /// 付箋をボードに貼る（None ではがす）
    pub fn set_note_board(&mut self, note: &str, board: Option<&str>) -> Result<(), String> {
        if let Some(b) = board {
            self.board(b).ok_or_else(|| format!("ないボードです: {b}"))?;
        }
        self.change(|s| {
            let n = s.notes.iter_mut().find(|n| n.id == note).ok_or_else(|| format!("ない付箋です: {note}"))?;
            n.board = board.map(str::to_string);
            Ok(())
        })
    }

    /// ボードの位置・大きさを覚える（notes.json へは flush でまとめて書く）。たたんでいる間の高さは覚えない
    pub fn set_board_geometry(&mut self, id: &str, pos: Option<(f64, f64)>, size: Option<(f64, f64)>) {
        if let Some(b) = self.boards.iter_mut().find(|b| b.id == id) {
            if let Some((x, y)) = pos {
                b.x = Some(x);
                b.y = Some(y);
            }
            if let Some((w, h)) = size {
                b.width = w.max(BOARD_MIN_WIDTH);
                if !b.folded {
                    b.height = h.max(BOARD_MIN_HEIGHT);
                }
            }
            self.dirty = true;
        }
    }

    /// 今の保存場所
    pub fn notes_dir(&self) -> PathBuf {
        self.notes_dir.clone().unwrap_or_else(|| self.app_dir.join("notes"))
    }

    /// 既定の保存場所
    pub fn default_notes_dir(&self) -> PathBuf {
        self.app_dir.join("notes")
    }

    fn trash_dir(&self) -> PathBuf {
        self.app_dir.join("trash")
    }

    /// 今の保存場所が見つからないか
    pub fn dir_missing(&self) -> bool {
        self.check_dir().is_err()
    }

    /// 保存場所があるか（USB を外した・フォルダを消した、などで読めないときは付箋を書き換えない）
    fn check_dir(&self) -> Result<PathBuf, String> {
        let dir = self.notes_dir();
        if self.notes_dir.is_none() {
            // 既定の場所はアプリのものなので、なければ作り直す
            let _ = fs::create_dir_all(&dir);
        }
        if dir.is_dir() {
            Ok(dir)
        } else {
            Err(format!("保存場所が見つかりません：{}", dir.display()))
        }
    }

    fn md_path(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err(format!("不正な id: {id}"));
        }
        let n = self.get(id).ok_or_else(|| format!("ない付箋です: {id}"))?;
        if !valid_file_name(&n.file) {
            return Err(format!("使えないファイル名: {}", n.file));
        }
        Ok(self.check_dir()?.join(&n.file))
    }

    fn save_index(&mut self) -> Result<(), String> {
        let ix = Index { notes_dir: self.notes_dir.clone(), notes: self.notes.clone(), boards: self.boards.clone() };
        let json = serde_json::to_vec_pretty(&ix).map_err(|e| e.to_string())?;
        write_atomic(&self.app_dir.join("notes.json"), &json).map_err(io)?;
        self.dirty = false;
        Ok(())
    }

    /// dir の中で使われていない名前（stem.md、stem (2).md …）を返す。except は今その付箋が使っている名前
    fn unique_name(&self, dir: &Path, stem: &str, except: Option<&str>, planned: &[String]) -> String {
        for n in 1.. {
            let name = if n == 1 { format!("{stem}.md") } else { format!("{stem} ({n}).md") };
            if except.is_some_and(|e| e.eq_ignore_ascii_case(&name)) {
                return name;
            }
            let taken = dir.join(&name).exists()
                || planned.iter().any(|p| p.eq_ignore_ascii_case(&name))
                || (dir == self.notes_dir().as_path() && self.notes.iter().any(|m| m.file.eq_ignore_ascii_case(&name)));
            if !taken {
                return name;
            }
        }
        unreachable!()
    }

    /// 位置・大きさだけを覚える（notes.json にはまだ書かない。flush でまとめて書く）。
    pub fn set_geometry(&mut self, id: &str, pos: Option<(f64, f64)>, size: Option<(f64, f64)>) {
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            if let Some((x, y)) = pos {
                n.x = Some(x);
                n.y = Some(y);
            }
            if let Some((w, h)) = size {
                n.width = w.max(MIN_WIDTH);
                n.height = h.max(MIN_HEIGHT);
            }
            self.dirty = true;
        }
    }

    /// 覚えただけの位置・大きさがあれば notes.json に書く。
    pub fn flush(&mut self) -> Result<(), String> {
        if self.dirty { self.save_index() } else { Ok(()) }
    }

    /// 新しい付箋を作る。meta の id・色・大きさなどはそのまま使い、ファイル名はここで決める（空の付箋は「付箋.md」）。
    pub fn create(&mut self, mut meta: NoteMeta) -> Result<NoteMeta, String> {
        if !valid_id(&meta.id) {
            return Err(format!("不正な id: {}", meta.id));
        }
        if self.get(&meta.id).is_some() {
            return Err(format!("id が重なっています: {}", meta.id));
        }
        let dir = self.check_dir()?;
        meta.file = self.unique_name(&dir, "付箋", None, &[]);
        meta.width = meta.width.max(MIN_WIDTH);
        meta.height = meta.height.max(MIN_HEIGHT);
        meta.opacity = clamp_opacity(meta.opacity);
        meta.board = meta.board.filter(|b| self.board(b).is_some());
        if !COLORS.contains(&meta.color.as_str()) {
            meta.color = "yellow".into();
        }
        let path = dir.join(&meta.file);
        write_atomic(&path, b"").map_err(io)?;
        self.notes.push(meta.clone());
        if let Err(e) = self.save_index() {
            self.notes.retain(|n| n.id != meta.id);
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        Ok(meta)
    }

    pub fn read(&self, id: &str) -> Result<String, String> {
        let path = self.md_path(id)?;
        if is_link(&path) {
            return Err("リンク（ショートカットのようなもの）になっているファイルは開きません".into());
        }
        if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_MD) {
            return Err(format!("ファイルが大きすぎます（{} MB まで）", MAX_MD / 1024 / 1024));
        }
        match fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| "UTF-8 ではないファイルです".to_string()),
            // 空の付箋として開くと、外で名前を変えた md と切れたまま書けてしまうので、読めないものとして扱う
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!(
                "ファイルが見つかりません（{}）。名前や場所を戻すとまた開けます。要らなければ 🗑 で外せます",
                path.display()
            )),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn write(&mut self, id: &str, content: &str) -> Result<(), String> {
        let path = self.md_path(id)?;
        write_atomic(&path, content.as_bytes()).map_err(io)
    }

    /// 書く前の中身（base）から、ファイルが外で書き換えられていれば、その中身を返す。
    /// 書こうとしている中身と同じ・空・ファイルがないときは、上書きしても失うものがないので None
    fn outside_change(&self, id: &str, base: &str, content: &str) -> Result<Option<Vec<u8>>, String> {
        match fs::read(self.md_path(id)?) {
            Ok(bytes) => {
                let disk = normalize(&String::from_utf8_lossy(&bytes));
                let safe = disk == normalize(base) || disk == normalize(content) || disk.trim().is_empty();
                Ok((!safe).then_some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn has_conflict(&self, id: &str, base: &str, content: &str) -> Result<bool, String> {
        Ok(self.outside_change(id, base, content)?.is_some())
    }

    /// 付箋の中身を書く。外で書き換えられていたら、その中身を別の付箋（copy）に残してから書く。
    /// 残した付箋を返す。残せなければ書かない
    pub fn save(&mut self, id: &str, base: &str, content: &str, copy: Option<NoteMeta>) -> Result<Option<NoteMeta>, String> {
        let kept = match self.outside_change(id, base, content)? {
            None => None,
            Some(theirs) => {
                let mut meta = copy.ok_or("外で書き換えられています")?;
                if !valid_id(&meta.id) || self.get(&meta.id).is_some() {
                    return Err(format!("不正な id: {}", meta.id));
                }
                let n = self.get(id).ok_or("ない付箋です")?;
                let name: String = n.file[..n.file.len() - 3].chars().take(30).collect();
                let (dir, title) = (self.check_dir()?, format!("{name}（別の所で書かれた分）"));
                meta.file = self.unique_name(&dir, &stem_from_title(&title), None, &[]);
                meta.title = title;
                let path = dir.join(&meta.file);
                write_atomic(&path, &theirs).map_err(io)?;
                let added = self.change(|s| {
                    s.notes.push(meta.clone());
                    Ok(())
                });
                if let Err(e) = added {
                    let _ = fs::remove_file(&path);
                    return Err(e);
                }
                Some(meta)
            }
        };
        self.write(id, content)?;
        Ok(kept)
    }

    /// 画像を置くフォルダ（保存場所がなければエラー）。読み書きはロックの外で行うため、場所だけを返す
    pub fn images_dir(&self) -> Result<PathBuf, String> {
        Ok(self.check_dir()?.join(IMAGES))
    }

    #[cfg(test)]
    pub fn save_image(&self, data: &[u8]) -> Result<String, String> {
        save_image_in(&self.images_dir()?, data)
    }

    #[cfg(test)]
    pub fn read_image(&self, name: &str) -> Result<Vec<u8>, String> {
        read_image_in(&self.images_dir()?, name)
    }

    /// AI が最後に書いた中身の指紋を覚える
    pub fn set_ai_wrote(&mut self, id: &str, print: Option<String>) -> Result<(), String> {
        self.change(|s| {
            let n = s.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| format!("ない付箋です: {id}"))?;
            n.ai_wrote = print;
            Ok(())
        })
    }

    /// 付箋のファイルがないか（保存場所そのものが見つからないときは false）
    pub fn file_missing(&self, id: &str) -> bool {
        self.md_path(id).is_ok_and(|p| !p.exists())
    }

    /// まだ付箋にしていない .md の数
    pub fn adoptable_count(&self) -> usize {
        let Ok(entries) = fs::read_dir(self.notes_dir()) else { return 0 };
        entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|f| crate::sync::adoptable(f) && !self.notes.iter().any(|n| n.file.eq_ignore_ascii_case(f)))
            .count()
    }

    /// file が保存場所にあり、ほかの付箋が使っていないことを確かめる
    fn free_file(&self, file: &str) -> Result<PathBuf, String> {
        let path = self.check_dir()?.join(file);
        if !valid_file_name(file) || !path.is_file() || self.notes.iter().any(|n| n.file.eq_ignore_ascii_case(file)) {
            return Err(format!("付箋にできないファイルです: {file}"));
        }
        Ok(path)
    }

    /// 保存場所にある .md を付箋にする
    pub fn adopt(&mut self, file: &str, mut meta: NoteMeta) -> Result<NoteMeta, String> {
        let path = self.free_file(file)?;
        if !valid_id(&meta.id) || self.get(&meta.id).is_some() {
            return Err(format!("不正な id: {}", meta.id));
        }
        meta.title = title_from_stem(&file[..file.len() - 3], &fs::read_to_string(path).unwrap_or_default());
        meta.file = file.to_string();
        self.change(|s| {
            s.notes.push(meta.clone());
            Ok(meta)
        })
    }

    /// 付箋を、外で名前が変わったファイルにつなぎ直す
    pub fn relink(&mut self, id: &str, file: &str) -> Result<(), String> {
        let path = self.free_file(file)?;
        let title = title_from_stem(&file[..file.len() - 3], &fs::read_to_string(path).unwrap_or_default());
        self.change(|s| {
            let n = s.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| format!("ない付箋です: {id}"))?;
            (n.file, n.prev_file, n.title) = (file.to_string(), None, title);
            Ok(())
        })
    }

    /// タイトル欄の文字を変え、ファイル名も合わせる。整えた文字を返す
    pub fn set_title(&mut self, id: &str, title: &str) -> Result<String, String> {
        let title = clean_title(title);
        let before = self.get(id).ok_or_else(|| format!("ない付箋です: {id}"))?.title.clone();
        let put = |notes: &mut Vec<NoteMeta>, t: &str| {
            if let Some(n) = notes.iter_mut().find(|n| n.id == id) {
                n.title = t.to_string();
            }
        };
        put(&mut self.notes, &title);
        if let Err(e) = self.save_index() {
            put(&mut self.notes, &before);
            return Err(e);
        }
        let content = self.read(id)?;
        self.settle_name(id, &content)?;
        Ok(title)
    }

    /// ファイル名を、タイトル（空なら本文の1行目）に合わせる
    pub fn settle_name(&mut self, id: &str, content: &str) -> Result<String, String> {
        let title = self.get(id).map(|n| n.title.clone()).unwrap_or_default();
        let title = if title.is_empty() { title_of(content) } else { title };
        self.rename(id, &title)
    }

    /// 題名に合わせてファイル名を変える（変わらなければ何もしない）。新しいファイル名を返す。
    pub fn rename(&mut self, id: &str, title: &str) -> Result<String, String> {
        let old_path = self.md_path(id)?;
        let dir = self.check_dir()?;
        let current = self.get(id).map(|n| n.file.clone()).unwrap_or_default();
        let name = self.unique_name(&dir, &stem_from_title(title), Some(&current), &[]);
        if name == current {
            return Ok(name);
        }
        // 先に notes.json へ新旧の名前を書き、それから変える（間で落ちても、開き直しでどちらかが見つかる）
        self.set_file(id, &name, Some(&current));
        if let Err(e) = self.save_index() {
            self.set_file(id, &current, None);
            return Err(e);
        }
        if old_path.exists() {
            if let Err(e) = fs::rename(&old_path, dir.join(&name)) {
                self.set_file(id, &current, None);
                self.dirty = true;
                return Err(io(e));
            }
        }
        self.set_file(id, &name, None);
        self.dirty = true; // 前の名前は、次の flush で notes.json から消える
        Ok(name)
    }

    fn set_file(&mut self, id: &str, file: &str, prev: Option<&str>) {
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.file = file.to_string();
            n.prev_file = prev.map(str::to_string);
        }
    }

    /// 位置・大きさ・色・最前面を直す（None の項目はそのまま）。
    pub fn update_meta(
        &mut self,
        id: &str,
        pos: Option<(f64, f64)>,
        size: Option<(f64, f64)>,
        color: Option<&str>,
        on_top: Option<bool>,
    ) -> Result<NoteMeta, String> {
        if let Some(c) = color {
            if !COLORS.contains(&c) {
                return Err(format!("使えない色: {c}"));
            }
        }
        let n = self.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| format!("ない付箋です: {id}"))?;
        if let Some((x, y)) = pos {
            n.x = Some(x);
            n.y = Some(y);
        }
        if let Some((w, h)) = size {
            n.width = w.max(MIN_WIDTH);
            n.height = h.max(MIN_HEIGHT);
        }
        if let Some(c) = color {
            n.color = c.to_string();
        }
        if let Some(t) = on_top {
            n.on_top = t;
        }
        let out = n.clone();
        self.save_index()?;
        Ok(out)
    }

    /// 不透明度を変える（0.3〜1.0 に収める）。
    pub fn set_opacity(&mut self, id: &str, opacity: f64) -> Result<NoteMeta, String> {
        let opacity = clamp_opacity(opacity);
        let n = self.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| format!("ない付箋です: {id}"))?;
        n.opacity = opacity;
        let out = n.clone();
        self.save_index()?;
        Ok(out)
    }

    /// 付箋ごとの文字の大きさ（None で設定の大きさに戻す）。
    pub fn set_font_size(&mut self, id: &str, size: Option<f64>) -> Result<NoteMeta, String> {
        let size = size.and_then(clamp_font_size);
        let n = self.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| format!("ない付箋です: {id}"))?;
        n.font_size = size;
        let out = n.clone();
        self.save_index()?;
        Ok(out)
    }

    /// 削除。中身はアプリのフォルダの trash へ移すだけ（完全には消さない）。
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let n = self.get(id).cloned().ok_or_else(|| format!("ない付箋です: {id}"))?;
        // 保存場所が見つからないときは消さない（一覧から外すと、つなぎ直しても戻らないため）
        let path = self.md_path(id)?;
        let mut moved: Option<PathBuf> = None;
        if path.exists() {
            let trash = self.trash_dir();
            fs::create_dir_all(&trash).map_err(io)?;
            let stem = &n.file[..n.file.len() - 3];
            let dst = trash.join(self.unique_name(&trash, &format!("{stem}-{}", now_secs()), None, &[]));
            move_file(&path, &dst).map_err(io)?;
            moved = Some(dst);
        }
        let before = self.notes.clone();
        self.notes.retain(|m| m.id != id);
        if let Err(e) = self.save_index() {
            self.notes = before;
            if let Some(dst) = moved {
                let _ = move_file(&dst, &path);
            }
            return Err(e);
        }
        Ok(())
    }

    /// 今の中身の控えを、消した付箋（trash）に残す。控えの名前を返す
    pub fn backup(&self, id: &str) -> Result<String, String> {
        let path = self.md_path(id)?;
        let trash = self.trash_dir();
        fs::create_dir_all(&trash).map_err(io)?;
        let stem: String = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(40).collect();
        let name = self.unique_name(&trash, &format!("{stem}（AI が直す前）-{}", now_secs()), None, &[]);
        copy_verified(&path, &trash.join(&name)).map_err(io)?;
        Ok(name)
    }

    /// trash の一覧（新しい順）
    pub fn list_trash(&self) -> Vec<TrashItem> {
        let Ok(entries) = fs::read_dir(self.trash_dir()) else { return Vec::new() };
        let mut items: Vec<TrashItem> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if !valid_file_name(&name) {
                    return None;
                }
                let deleted = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                // 名前の末尾の「-<秒>」があれば、それを消した時刻にする
                let stem = &name[..name.len() - 3];
                let deleted = stem
                    .rsplit_once('-')
                    .and_then(|(_, s)| s.split(' ').next()?.parse::<u64>().ok())
                    .filter(|s| *s > 1_000_000_000)
                    .unwrap_or(deleted);
                let head: String = fs::read(e.path())
                    .map(|b| String::from_utf8_lossy(&b).chars().take(200).collect())
                    .unwrap_or_default();
                let title = title_from_stem(trash_base(stem), &head);
                Some(TrashItem { title, name, head, deleted })
            })
            .collect();
        items.sort_by(|a, b| b.deleted.cmp(&a.deleted).then(a.name.cmp(&b.name)));
        items
    }

    /// trash から戻す。meta は新しい付箋の窓の情報（id・色など）。ファイル名は消す前の名前に戻す（重なれば番号）。
    pub fn restore(&mut self, name: &str, mut meta: NoteMeta) -> Result<NoteMeta, String> {
        if !valid_file_name(name) {
            return Err(format!("使えないファイル名: {name}"));
        }
        let src = self.trash_dir().join(name);
        if !src.is_file() {
            return Err(format!("trash にありません: {name}"));
        }
        if !valid_id(&meta.id) || self.get(&meta.id).is_some() {
            return Err(format!("不正な id: {}", meta.id));
        }
        let dir = self.check_dir()?;
        let stem = &name[..name.len() - 3];
        let base = trash_base(stem);
        meta.title = title_from_stem(base, &String::from_utf8_lossy(&fs::read(&src).unwrap_or_default()));
        meta.file = self.unique_name(&dir, &stem_from_title(base), None, &[]);
        let dst = dir.join(&meta.file);
        move_file(&src, &dst).map_err(io)?;
        self.notes.push(meta.clone());
        if let Err(e) = self.save_index() {
            self.notes.retain(|n| n.id != meta.id);
            let _ = move_file(&dst, &src);
            return Err(e);
        }
        Ok(meta)
    }

    /// trash を空にする（完全に消す）。消した数を返す。
    /// keep_images なら、貼ってあった画像は消さない（同期フォルダでは、その画像を貼った .md がまだ届いていないことがあるため）
    pub fn empty_trash(&mut self, keep_images: bool) -> Result<usize, String> {
        let mut n = 0;
        let mut images = Vec::new();
        for item in self.list_trash() {
            let path = self.trash_dir().join(&item.name);
            images.extend(image_refs(&String::from_utf8_lossy(&fs::read(&path).unwrap_or_default())));
            fs::remove_file(path).map_err(io)?;
            n += 1;
        }
        if !keep_images {
            self.remove_unused_images(images);
        }
        Ok(n)
    }

    /// 消した付箋に貼ってあった画像を消す。このアプリが置いたもので、保存場所（下のフォルダも）の .md のどれにもないものだけ。
    /// .md を1つでも読めなければ、使っているかもしれないので消さない
    fn remove_unused_images(&self, images: Vec<String>) {
        let dir = self.notes_dir();
        let Some(used) = md_texts(&dir) else { return };
        if is_link(&dir.join(IMAGES)) {
            return;
        }
        for name in images.iter().filter(|n| n.starts_with("fusen-") && !used.contains(&n.to_lowercase())) {
            let path = dir.join(IMAGES).join(name);
            if !is_link(&path) {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// 移す付箋の数（ファイルがあるもの）
    pub fn movable_count(&self) -> usize {
        self.notes.iter().filter(|n| self.md_path(&n.id).is_ok_and(|p| p.exists())).count()
    }

    /// dir が今の保存場所と同じか
    pub fn is_current_dir(&self, dir: &Path) -> bool {
        match (fs::canonicalize(self.notes_dir()), fs::canonicalize(dir)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// 既定の場所なら None、それ以外は Some
    fn dir_setting(&self, dir: &Path) -> Option<PathBuf> {
        let same = matches!((fs::canonicalize(dir), fs::canonicalize(self.default_notes_dir())), (Ok(a), Ok(b)) if a == b);
        (!same).then(|| dir.to_path_buf())
    }

    /// 今の保存場所が見つからないときに、付箋を移さず場所だけ変える。
    /// 新しい場所に同じ名前の md があれば、それがその付箋になる（フォルダの名前を変えた・移したとき用）
    pub fn switch_dir(&mut self, new_dir: &Path) -> Result<(), String> {
        if !self.dir_missing() {
            return Err("今の保存場所が使えるので、場所だけを変えることはできません".into());
        }
        fs::create_dir_all(new_dir).map_err(io)?;
        let prev = self.notes_dir.clone();
        self.notes_dir = self.dir_setting(new_dir);
        if let Err(e) = self.save_index() {
            self.notes_dir = prev;
            return Err(e);
        }
        Ok(())
    }

    /// 保存場所を変えて、付箋を移す。全部写して確かめてから notes.json を書き換え、そのあと元を消す。
    /// 1枚でも写せなければ、写した分を消して元のまま（エラーを返す）。
    pub fn move_to(&mut self, new_dir: &Path) -> Result<MoveResult, String> {
        let old_dir = self.check_dir()?;
        fs::create_dir_all(new_dir).map_err(io)?;
        if self.is_current_dir(new_dir) {
            return Ok(MoveResult { moved: 0, left: 0 });
        }
        let mut planned: Vec<String> = Vec::new();
        let mut plan: Vec<(String, PathBuf, String)> = Vec::new(); // (id, 元のパス, 新しい名前)
        for n in &self.notes {
            let stem = &n.file[..n.file.len() - 3];
            let name = self.unique_name(new_dir, stem, None, &planned);
            planned.push(name.clone());
            // ファイルがない付箋も、移す先に元からある md とつながらないよう、空いている名前にする
            plan.push((n.id.clone(), old_dir.join(&n.file), name));
        }
        let mut copied: Vec<(PathBuf, PathBuf)> = Vec::new(); // (元, 写した先)
        let undo = |copied: &[(PathBuf, PathBuf)]| {
            for (_, dst) in copied {
                let _ = fs::remove_file(dst);
            }
        };
        for (_, src, name) in &plan {
            if !src.exists() {
                continue;
            }
            let dst = new_dir.join(name);
            if let Err(e) = copy_verified(src, &dst) {
                undo(&copied);
                return Err(format!("{} を写せませんでした：{e}", src.display()));
            }
            copied.push((src.clone(), dst));
        }
        // 付箋（消した付箋も）に貼ってある画像も移す
        let mut images: Vec<String> = plan.iter().map(|p| p.1.clone())
            .chain(self.list_trash().iter().map(|t| self.trash_dir().join(&t.name)))
            .flat_map(|p| image_refs(&String::from_utf8_lossy(&fs::read(p).unwrap_or_default())))
            .collect();
        images.sort();
        images.dedup();
        let mut copied_images: Vec<(PathBuf, PathBuf)> = Vec::new();
        for name in &images {
            let (src, dst) = (old_dir.join(IMAGES).join(name), new_dir.join(IMAGES).join(name));
            if !src.is_file() || is_link(&src) || is_link(&old_dir.join(IMAGES)) {
                continue;
            }
            let res = fs::create_dir_all(new_dir.join(IMAGES)).and_then(|_| {
                // 移す先に同じ画像がもうあれば、そのまま使う
                if dst.exists() && fs::read(&dst)? == fs::read(&src)? { Ok(false) } else { copy_verified(&src, &dst).map(|_| true) }
            });
            match res {
                Ok(true) => copied_images.push((src, dst)),
                Ok(false) => {}
                Err(e) => {
                    undo(&copied);
                    undo(&copied_images);
                    return Err(format!("画像 {name} を写せませんでした：{e}"));
                }
            }
        }
        let (prev_dir, prev_notes) = (self.notes_dir.clone(), self.notes.clone());
        for (id, _, name) in &plan {
            self.set_file(id, name, None);
        }
        self.notes_dir = self.dir_setting(new_dir);
        if let Err(e) = self.save_index() {
            self.notes_dir = prev_dir;
            self.notes = prev_notes;
            undo(&copied);
            undo(&copied_images);
            return Err(e);
        }
        let left = copied.iter().filter(|(src, _)| fs::remove_file(src).is_err()).count();
        // 元の画像を消すのは、このアプリが置いたもので、元の場所に残るほかの .md が貼っていないものだけ
        let left_md = md_texts(&old_dir);
        let left_image = |s: &Path| {
            let name = s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            !name.starts_with("fusen-") || is_link(s) || left_md.as_ref().is_none_or(|t| t.contains(&name.to_lowercase()))
        };
        for (src, _) in copied_images.iter().filter(|(s, _)| !left_image(s)) {
            let _ = fs::remove_file(src);
        }
        Ok(MoveResult { moved: copied.len(), left })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path().join("app")).unwrap();
        (dir, s)
    }

    fn new(s: &mut Store, id: &str) -> NoteMeta {
        s.create(NoteMeta::new(id)).unwrap()
    }

    #[test]
    fn id_の検査() {
        assert!(valid_id("abc-123"));
        assert!(!valid_id(""));
        assert!(!valid_id("../evil"));
        assert!(!valid_id("a/b"));
        assert!(!valid_id("ABC"));
        assert!(!valid_id(&"a".repeat(65)));
    }

    #[test]
    fn ファイル名の検査と題名からの名前() {
        assert!(valid_file_name("今日のメモ.md"));
        assert!(!valid_file_name("../x.md"));
        assert!(!valid_file_name("a\\b.md"));
        assert!(!valid_file_name("x.txt"));
        assert!(!valid_file_name(".md"));
        assert_eq!(stem_from_title("今日の メモ"), "今日の メモ");
        assert_eq!(stem_from_title("a/b:c*d?"), "a b c d");
        assert_eq!(stem_from_title("  ...  "), "付箋");
        assert_eq!(stem_from_title("末尾の点..."), "末尾の点");
        assert_eq!(stem_from_title("con"), "_con");
        assert_eq!(stem_from_title("CON.2026"), "_CON.2026");
        assert!(!valid_file_name("nul.メモ.md"));
        assert!(valid_file_name("contents.md"));
        assert_eq!(stem_from_title(&"あ".repeat(80)).chars().count(), 50);
        assert_eq!(stem_from_title("改行\nあり"), "改行 あり");
    }

    #[test]
    fn 中身から題名を取る() {
        assert_eq!(title_of("\n\n# 買い物 \n牛乳"), "買い物");
        assert_eq!(title_of("- [ ] **電話** する"), "電話 する");
        assert_eq!(title_of("> 引用の題"), "引用の題");
        assert_eq!(title_of(""), "");
    }

    #[test]
    fn 作って書いて開き直すと残る() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "# 見出し\n- [ ] やる").unwrap();
        s.update_meta("n1", Some((10.0, 20.0)), Some((400.0, 350.0)), Some("pink"), Some(true)).unwrap();
        s.set_font_size("n1", Some(18.0)).unwrap();
        drop(s);

        let s2 = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s2.read("n1").unwrap(), "# 見出し\n- [ ] やる");
        let m = s2.get("n1").unwrap();
        assert_eq!((m.x, m.y), (Some(10.0), Some(20.0)));
        assert_eq!((m.width, m.height), (400.0, 350.0));
        assert_eq!(m.color, "pink");
        assert!(m.on_top);
        assert_eq!(m.font_size, Some(18.0));
    }

    #[test]
    fn 保存場所には_md_だけを置く() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "x").unwrap();
        s.delete("n1").unwrap();
        let names: Vec<String> = fs::read_dir(dir.path().join("app").join("notes"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(names.is_empty(), "{names:?}");
        assert!(dir.path().join("app").join("notes.json").exists());
        assert_eq!(s.list_trash().len(), 1);
    }

    #[test]
    fn 題名でファイル名を付け_重なれば番号() {
        let (dir, mut s) = store();
        let notes = dir.path().join("app").join("notes");
        assert_eq!(new(&mut s, "n1").file, "付箋.md");
        assert_eq!(new(&mut s, "n2").file, "付箋 (2).md");
        s.write("n1", "# 買い物\n牛乳").unwrap();
        assert_eq!(s.rename("n1", "買い物").unwrap(), "買い物.md");
        assert_eq!(s.read("n1").unwrap(), "# 買い物\n牛乳");
        assert!(!notes.join("付箋.md").exists());
        // 保存場所に元からある同じ名前のファイルは上書きしない
        fs::write(notes.join("予定.md"), "ほかの道具のメモ").unwrap();
        assert_eq!(s.rename("n2", "予定").unwrap(), "予定 (2).md");
        assert_eq!(fs::read_to_string(notes.join("予定.md")).unwrap(), "ほかの道具のメモ");
        // 同じ題名のままなら変えない
        assert_eq!(s.rename("n1", "買い物").unwrap(), "買い物.md");
    }

    #[test]
    fn 不正な_id_や色は受け付けない() {
        let (_d, mut s) = store();
        assert!(s.create(NoteMeta::new("../x")).is_err());
        assert!(s.read("..\\x").is_err());
        new(&mut s, "n1");
        assert!(s.create(NoteMeta::new("n1")).is_err());
        assert!(s.update_meta("n1", None, None, Some("red;"), None).is_err());
        assert_eq!(s.update_meta("n1", None, None, Some("black"), None).unwrap().color, "black");
        assert!(s.write("nope", "x").is_err());
    }

    #[test]
    fn notes_json_に書かれた変なファイル名は使わない() {
        let (dir, s) = store();
        drop(s);
        let app = dir.path().join("app");
        fs::write(
            app.join("notes.json"),
            r#"{"notes":[{"id":"n1","x":null,"y":null,"width":300.0,"height":300.0,"color":"pink","on_top":false,"file":"..\\..\\evil.md"}]}"#,
        )
        .unwrap();
        let s2 = Store::open(app).unwrap();
        assert_eq!(s2.get("n1").unwrap().file, "n1.md");
    }

    #[test]
    fn 小さすぎる大きさは下限に揃える() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        let m = s.update_meta("n1", None, Some((10.0, 10.0)), None, None).unwrap();
        assert_eq!((m.width, m.height), (MIN_WIDTH, MIN_HEIGHT));
    }

    #[test]
    fn 削除は_trash_へ移し_戻せる_空にできる() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "# 消すメモ\n本文").unwrap();
        s.rename("n1", "消すメモ").unwrap();
        s.delete("n1").unwrap();
        assert!(s.get("n1").is_none());
        let trash = s.list_trash();
        assert_eq!(trash.len(), 1);
        assert!(trash[0].head.starts_with("# 消すメモ"));
        let m = s.restore(&trash[0].name, NoteMeta::new("n2")).unwrap();
        assert_eq!(m.file, "消すメモ.md");
        assert_eq!(s.read("n2").unwrap(), "# 消すメモ\n本文");
        assert!(s.list_trash().is_empty());
        assert!(s.restore("../x.md", NoteMeta::new("n3")).is_err());

        new(&mut s, "n3");
        s.delete("n3").unwrap();
        assert_eq!(s.empty_trash(false).unwrap(), 1);
        assert!(s.list_trash().is_empty());
        drop(s);
        let s2 = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s2.notes().len(), 1);
    }

    #[test]
    fn 前の版の置き方から移す() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        let notes = app.join("notes");
        fs::create_dir_all(notes.join("trash")).unwrap();
        fs::write(notes.join("n1.md"), "前の版のメモ").unwrap();
        fs::write(notes.join("trash").join("n0-1796884228.md"), "消したメモ").unwrap();
        fs::write(
            notes.join("notes.json"),
            r#"{"notes":[{"id":"n1","x":5.0,"y":6.0,"width":300.0,"height":300.0,"color":"pink","on_top":false}]}"#,
        )
        .unwrap();
        let s = Store::open(app.clone()).unwrap();
        assert!(app.join("notes.json").exists());
        assert!(!notes.join("notes.json").exists());
        assert!(app.join("trash").join("n0-1796884228.md").exists());
        let m = s.get("n1").unwrap();
        assert_eq!((m.file.as_str(), m.color.as_str(), m.x, m.opacity), ("n1.md", "pink", Some(5.0), 1.0));
        assert_eq!(s.read("n1").unwrap(), "前の版のメモ");
        assert_eq!(s.list_trash()[0].deleted, 1796884228);
    }

    #[test]
    fn notes_json_が壊れても既定の場所の_md_は拾う() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事なメモ").unwrap();
        s.rename("n1", "大事なメモ").unwrap();
        drop(s);
        let app = dir.path().join("app");
        fs::write(app.join("notes.json"), "{壊れた").unwrap();
        let s2 = Store::open(app.clone()).unwrap();
        assert_eq!(s2.notes().len(), 1);
        let id = s2.notes()[0].id.clone();
        assert_eq!(s2.read(&id).unwrap(), "大事なメモ");
        let broken = fs::read_dir(&app)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("notes.broken-"))
            .count();
        assert_eq!(broken, 1);
    }

    #[test]
    fn utf8_でない_md_は読めないとして返し_元は残す() {
        let (dir, s) = store();
        drop(s);
        let notes = dir.path().join("app").join("notes");
        fs::write(notes.join("sjis.md"), [0x82u8, 0xa0, 0x82, 0xa2]).unwrap();
        let s2 = Store::open(dir.path().join("app")).unwrap();
        assert!(s2.get("sjis").is_some());
        assert!(s2.read("sjis").is_err());
        assert_eq!(fs::read(notes.join("sjis.md")).unwrap(), vec![0x82u8, 0xa0, 0x82, 0xa2]);
    }

    #[test]
    fn notes_json_が読めないときは上書きせず止める() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        fs::create_dir_all(app.join("notes.json")).unwrap(); // フォルダなので読めない
        assert!(Store::open(app.clone()).is_err());
        assert!(app.join("notes.json").is_dir());
    }

    #[test]
    fn 位置と大きさは_flush_でまとめて書く() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.set_geometry("n1", Some((5.0, 6.0)), Some((400.0, 10.0)));
        let app = dir.path().join("app");
        let before = Store::open(app.clone()).unwrap();
        assert_eq!(before.get("n1").unwrap().x, None);
        s.flush().unwrap();
        let after = Store::open(app).unwrap();
        let m = after.get("n1").unwrap();
        assert_eq!((m.x, m.y, m.width, m.height), (Some(5.0), Some(6.0), 400.0, MIN_HEIGHT));
    }

    #[test]
    fn 不透明度と文字の大きさは範囲に収める() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        assert_eq!(s.set_opacity("n1", 0.1).unwrap().opacity, 0.3);
        assert_eq!(s.set_opacity("n1", 5.0).unwrap().opacity, 1.0);
        assert_eq!(s.set_opacity("n1", f64::NAN).unwrap().opacity, 1.0);
        assert_eq!(s.set_opacity("n1", 0.734).unwrap().opacity, 0.73);
        assert_eq!(s.set_font_size("n1", Some(100.0)).unwrap().font_size, Some(40.0));
        assert_eq!(s.set_font_size("n1", Some(f64::NAN)).unwrap().font_size, None);
        assert_eq!(s.set_font_size("n1", None).unwrap().font_size, None);
        s.set_opacity("n1", 0.7).unwrap();
        drop(s);
        assert_eq!(Store::open(dir.path().join("app")).unwrap().get("n1").unwrap().opacity, 0.7);
    }

    #[test]
    fn 保存場所を移す_全部写してから元を消す() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "# 買い物").unwrap();
        s.rename("n1", "買い物").unwrap();
        new(&mut s, "n2");
        let other = dir.path().join("vault");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("買い物.md"), "元からあるメモ").unwrap();
        assert_eq!(s.movable_count(), 2);
        assert_eq!(s.move_to(&other).unwrap(), MoveResult { moved: 2, left: 0 });
        assert_eq!(s.notes_dir(), other);
        assert_eq!(s.get("n1").unwrap().file, "買い物 (2).md");
        assert_eq!(s.read("n1").unwrap(), "# 買い物");
        assert_eq!(fs::read_to_string(other.join("買い物.md")).unwrap(), "元からあるメモ");
        assert!(!dir.path().join("app").join("notes").join("買い物.md").exists());
        drop(s);
        // 開き直しても新しい場所。元からある md は付箋にしない
        let s2 = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s2.notes().len(), 2);
        assert_eq!(s2.read("n1").unwrap(), "# 買い物");
    }

    #[test]
    fn 移せないときは元のまま() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事").unwrap();
        // 移す先が「ファイル」なのでフォルダを作れない
        let bad = dir.path().join("file.txt");
        fs::write(&bad, "x").unwrap();
        assert!(s.move_to(&bad).is_err());
        assert_eq!(s.notes_dir(), dir.path().join("app").join("notes"));
        assert_eq!(s.read("n1").unwrap(), "大事");
    }

    #[test]
    fn 保存場所が見つからないときは書き換えない() {
        let (dir, mut s) = store();
        let usb = dir.path().join("usb");
        fs::create_dir_all(&usb).unwrap();
        new(&mut s, "n1");
        s.write("n1", "外のメモ").unwrap();
        s.move_to(&usb).unwrap();
        drop(s);
        fs::rename(&usb, dir.path().join("usb-外した")).unwrap();
        let mut s2 = Store::open(dir.path().join("app")).unwrap();
        assert!(s2.read("n1").is_err());
        assert!(s2.write("n1", "").is_err());
        assert!(s2.create(NoteMeta::new("n2")).is_err());
    }

    #[test]
    fn 一時ファイルは付箋と_notes_json_で重ならない() {
        let (dir, mut s) = store();
        new(&mut s, "notes");
        s.write("notes", "名前が notes の付箋").unwrap();
        s.rename("notes", "notes").unwrap();
        drop(s);
        let s2 = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s2.read("notes").unwrap(), "名前が notes の付箋");
    }

    /// notes.json を書けなくする（同じ名前の一時ファイルの所にフォルダを置く）
    fn block_index(dir: &tempfile::TempDir) -> PathBuf {
        let p = dir.path().join("app").join("notes.json.tmp");
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn 別のドライブ用の写して消す移し方() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
        fs::write(&a, "中身").unwrap();
        copy_then_remove(&a, &b).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(&b).unwrap(), "中身");
        // 移す先に同じ名前があれば、どちらも変えない
        fs::write(&a, "別の中身").unwrap();
        assert!(copy_then_remove(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "別の中身");
        assert_eq!(fs::read_to_string(&b).unwrap(), "中身");
    }

    #[test]
    fn md_が外で消えたり名前が変わったら_空ではなく読めない付箋にする() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事").unwrap();
        let notes = dir.path().join("app").join("notes");
        fs::rename(notes.join("付箋.md"), notes.join("外で変えた.md")).unwrap();
        drop(s);
        let mut s2 = Store::open(dir.path().join("app")).unwrap();
        assert!(s2.read("n1").unwrap_err().contains("見つかりません"));
        // 戻せばまた読める。要らなければ外せる（外で変えた md には触らない）
        s2.delete("n1").unwrap();
        assert!(s2.list_trash().is_empty());
        assert_eq!(fs::read_to_string(notes.join("外で変えた.md")).unwrap(), "大事");
    }

    #[test]
    fn notes_json_を書けないときの改名は元のまま() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事").unwrap();
        let b = block_index(&dir);
        assert!(s.rename("n1", "新しい題").is_err());
        assert_eq!(s.read("n1").unwrap(), "大事");
        fs::remove_dir(b).unwrap();
        drop(s);
        assert_eq!(Store::open(dir.path().join("app")).unwrap().read("n1").unwrap(), "大事");
    }

    #[test]
    fn 改名の途中で落ちても_開き直すと読める() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事").unwrap();
        // notes.json には新しい名前を書いたが、ファイルの名前を変える前に落ちた
        s.set_file("n1", "新しい題.md", Some("付箋.md"));
        s.save_index().unwrap();
        drop(s);
        let mut s2 = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s2.read("n1").unwrap(), "大事");
        // ふつうに変えたあとは、前の名前が notes.json に残らない
        s2.rename("n1", "新しい題").unwrap();
        s2.flush().unwrap();
        let json = fs::read_to_string(dir.path().join("app").join("notes.json")).unwrap();
        assert!(json.contains("新しい題.md") && !json.contains("prev_file"));
    }

    #[test]
    fn notes_json_を書けないときの削除と戻すは元のまま() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "大事").unwrap();
        let b = block_index(&dir);
        assert!(s.delete("n1").is_err());
        assert_eq!(s.read("n1").unwrap(), "大事");
        assert!(s.list_trash().is_empty());
        fs::remove_dir(&b).unwrap();
        s.delete("n1").unwrap();
        let name = s.list_trash()[0].name.clone();
        let b = block_index(&dir);
        assert!(s.restore(&name, NoteMeta::new("n2")).is_err());
        assert_eq!(s.list_trash().len(), 1);
        assert!(s.create(NoteMeta::new("n3")).is_err());
        fs::remove_dir(b).unwrap();
        assert!(s.notes().is_empty());
        assert!(fs::read_dir(dir.path().join("app").join("notes")).unwrap().next().is_none());
    }

    #[test]
    fn 保存場所がなくなったら_消さず_場所だけ変えて直せる() {
        let (dir, mut s) = store();
        let usb = dir.path().join("usb");
        new(&mut s, "n1");
        s.write("n1", "外のメモ").unwrap();
        s.move_to(&usb).unwrap();
        assert!(s.switch_dir(&dir.path().join("x")).is_err()); // 使えるうちは移すほうを使う
        let renamed = dir.path().join("名前を変えた");
        fs::rename(&usb, &renamed).unwrap();
        assert!(s.dir_missing());
        assert!(s.delete("n1").is_err());
        assert!(s.get("n1").is_some());
        // 名前を変えたフォルダを選び直すと、つながる
        s.switch_dir(&renamed).unwrap();
        assert_eq!(s.read("n1").unwrap(), "外のメモ");
        // 既定の場所に戻すこともできる
        fs::rename(&renamed, &usb).unwrap();
        let def = s.default_notes_dir();
        s.switch_dir(&def).unwrap();
        assert!(!s.dir_missing());
        assert!(s.create(NoteMeta::new("n2")).is_ok());
    }

    #[test]
    fn md_がない付箋を移しても_移す先の_md_とつながらない() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        fs::remove_file(dir.path().join("app").join("notes").join("付箋.md")).unwrap();
        let other = dir.path().join("vault");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("付箋.md"), "ほかの人のメモ").unwrap();
        assert_eq!(s.move_to(&other).unwrap(), MoveResult { moved: 0, left: 0 });
        assert!(s.read("n1").is_err());
        s.delete("n1").unwrap();
        assert_eq!(fs::read_to_string(other.join("付箋.md")).unwrap(), "ほかの人のメモ");
    }

    #[test]
    fn 移す途中で失敗したら_写した分を消す() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        new(&mut s, "n2");
        let other = dir.path().join("vault");
        let b = block_index(&dir);
        assert!(s.move_to(&other).is_err());
        fs::remove_dir(b).unwrap();
        assert!(fs::read_dir(&other).unwrap().next().is_none());
        assert!(s.read("n1").is_ok() && s.read("n2").is_ok());
    }

    #[test]
    fn タイトルがファイル名になり_空なら1行目() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "# 1行目\n本文").unwrap();
        assert_eq!(s.set_title("n1", "  買い物\n  メモ ").unwrap(), "買い物 メモ");
        assert_eq!(s.get("n1").unwrap().file, "買い物 メモ.md");
        // 本文を変えても、タイトルがあればファイル名はそのまま
        s.write("n1", "# 別の1行目").unwrap();
        assert_eq!(s.settle_name("n1", "# 別の1行目").unwrap(), "買い物 メモ.md");
        drop(s);
        let mut s = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s.get("n1").unwrap().title, "買い物 メモ");
        s.set_title("n1", "").unwrap();
        assert_eq!(s.get("n1").unwrap().file, "別の1行目.md");
        assert_eq!(clean_title(&"あ".repeat(200)).chars().count(), 80);
        assert!(s.set_title("nope", "x").is_err());
        let b = block_index(&dir);
        assert!(s.set_title("n1", "書けない").is_err());
        assert_eq!(s.get("n1").unwrap().title, "");
        fs::remove_dir(b).unwrap();
    }

    #[test]
    fn 消した付箋を戻すとタイトルも戻る() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "本文").unwrap();
        s.set_title("n1", "買い物").unwrap();
        s.delete("n1").unwrap();
        let t = s.list_trash();
        assert_eq!(t[0].title, "買い物");
        let m = s.restore(&t[0].name, NoteMeta::new("n2")).unwrap();
        assert_eq!((m.title.as_str(), m.file.as_str()), ("買い物", "買い物.md"));
        // タイトルのない付箋（1行目から付いた名前）は、空のまま
        assert_eq!(title_from_stem("本文 (2)", "本文"), "");
        assert_eq!(title_from_stem("付箋 (3)", ""), "");
        assert_eq!(title_from_stem("n1796950937396", "x"), "");
        assert_eq!(title_from_stem("会議 (2)", "x"), "会議");
        assert_eq!(title_from_stem("会議 (仮)", "x"), "会議 (仮)");
    }

    #[test]
    fn ボードに貼る_はがす_消す() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        new(&mut s, "n2");
        s.create_board(BoardMeta::new("b1")).unwrap();
        assert!(s.create_board(BoardMeta::new("b1")).is_err());
        s.set_note_board("n1", Some("b1")).unwrap();
        s.set_note_board("n2", Some("b1")).unwrap();
        assert!(s.set_note_board("n1", Some("ない")).is_err());
        assert!(s.set_note_board("ない", Some("b1")).is_err());
        s.set_note_board("n2", None).unwrap();
        s.update_board("b1", |b| b.title = " 仕事 ".into()).unwrap();
        s.write("n1", "本文").unwrap();
        drop(s);

        let mut s = Store::open(dir.path().join("app")).unwrap();
        assert_eq!(s.board_of("n1").unwrap().title, "仕事");
        assert!(s.board_of("n2").is_none());
        // ボードを消しても付箋は残る
        assert_eq!(s.delete_board("b1").unwrap(), ["n1"]);
        assert!(s.boards().is_empty());
        assert!(s.get("n1").unwrap().board.is_none());
        assert_eq!(s.read("n1").unwrap(), "本文");
    }

    #[test]
    fn たたんだボードの高さは覚えたまま() {
        let (_d, mut s) = store();
        s.create_board(BoardMeta::new("b1")).unwrap();
        s.set_board_geometry("b1", Some((10.0, 20.0)), Some((500.0, 300.0)));
        s.update_board("b1", |b| b.folded = true).unwrap();
        s.set_board_geometry("b1", None, Some((520.0, BOARD_FOLDED_HEIGHT)));
        let b = s.board("b1").unwrap();
        assert_eq!((b.x, b.width, b.height), (Some(10.0), 520.0, 300.0));
    }

    #[test]
    fn ボードの保存に失敗したら元に戻す() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        s.create_board(BoardMeta::new("b1")).unwrap();
        s.set_note_board("n1", Some("b1")).unwrap();
        let b = block_index(&dir);
        assert!(s.create_board(BoardMeta::new("b2")).is_err());
        assert!(s.set_note_board("n1", None).is_err());
        assert!(s.delete_board("b1").is_err());
        assert_eq!(s.boards().len(), 1);
        assert_eq!(s.board_of("n1").unwrap().id, "b1");
        fs::remove_dir(b).unwrap();
    }

    #[test]
    fn 前の版のデータや_ないボードでも開ける() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("app");
        fs::create_dir_all(&app).unwrap();
        let mut n = serde_json::to_value(NoteMeta::new("n1")).unwrap();
        fs::write(app.join("notes.json"), serde_json::json!({ "notes": [n.clone()] }).to_string()).unwrap();
        assert!(Store::open(app.clone()).unwrap().boards().is_empty());
        n["board"] = "gone".into();
        fs::write(app.join("notes.json"), serde_json::json!({ "notes": [n] }).to_string()).unwrap();
        assert!(Store::open(app).unwrap().get("n1").unwrap().board.is_none());
    }

    #[test]
    fn 外で書き換えられた中身を上書きしない() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "元").unwrap();
        // 外で変わっていなければ、そのまま書く
        assert!(s.save("n1", "元", "自分", None).unwrap().is_none());
        let path = s.notes_dir().join(&s.get("n1").unwrap().file);
        fs::write(&path, "別の端末").unwrap();
        assert!(s.has_conflict("n1", "自分", "自分の続き").unwrap());
        // 残す先がなければ書かない
        assert!(s.save("n1", "自分", "自分の続き", None).is_err());
        assert_eq!(s.read("n1").unwrap(), "別の端末");
        let kept = s.save("n1", "自分", "自分の続き", Some(NoteMeta::new("n2"))).unwrap().unwrap();
        assert_eq!(s.read("n1").unwrap(), "自分の続き");
        assert_eq!(s.read(&kept.id).unwrap(), "別の端末");
        // 改行の種類だけの違い・同じ中身・空は、分けない
        fs::write(&path, "a\r\nb").unwrap();
        assert!(!s.has_conflict("n1", "a\nb", "c").unwrap());
        assert!(!s.has_conflict("n1", "x", "a\nb").unwrap());
        fs::write(&path, "").unwrap();
        assert!(!s.has_conflict("n1", "x", "y").unwrap());
        fs::remove_file(&path).unwrap();
        assert!(!s.has_conflict("n1", "x", "y").unwrap());
    }

    #[test]
    fn 分けた付箋を残せなければ_上書きしない() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        let path = s.notes_dir().join(&s.get("n1").unwrap().file);
        fs::write(&path, "別の端末").unwrap();
        let b = block_index(&dir);
        assert!(s.save("n1", "元", "自分", Some(NoteMeta::new("n2"))).is_err());
        assert_eq!(s.read("n1").unwrap(), "別の端末");
        assert_eq!(s.notes().len(), 1);
        assert_eq!(fs::read_dir(s.notes_dir()).unwrap().count(), 1);
        fs::remove_dir(b).unwrap();
    }

    #[test]
    fn フォルダの_md_を付箋にする_つなぎ直す() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        s.write("n1", "x").unwrap();
        let dir = s.notes_dir();
        fs::write(dir.join("会議.md"), "議題").unwrap();
        fs::write(dir.join("README.md"), "x").unwrap();
        assert_eq!(s.adoptable_count(), 1);
        let m = s.adopt("会議.md", NoteMeta::new("n2")).unwrap();
        assert_eq!((m.title.as_str(), s.read("n2").unwrap().as_str()), ("会議", "議題"));
        assert!(s.adopt("会議.md", NoteMeta::new("n3")).is_err());
        assert!(s.adopt("../外.md", NoteMeta::new("n3")).is_err());
        assert!(s.adopt("ない.md", NoteMeta::new("n3")).is_err());
        fs::rename(dir.join("会議.md"), dir.join("打ち合わせ.md")).unwrap();
        assert!(s.file_missing("n2"));
        assert!(s.relink("n1", "会議.md").is_err());
        s.relink("n2", "打ち合わせ.md").unwrap();
        assert_eq!(s.get("n2").unwrap().title, "打ち合わせ");
        assert!(!s.file_missing("n2"));
    }

    #[test]
    fn 直す前の控えを残して_戻せる() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        s.set_title("n1", "買い物").unwrap();
        s.write("n1", "牛乳").unwrap();
        s.backup("n1").unwrap();
        s.backup("n1").unwrap();
        s.write("n1", "パン").unwrap();
        let t = s.list_trash();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].title, "買い物（AI が直す前）");
        s.restore(&t[0].name, NoteMeta::new("n2")).unwrap();
        assert_eq!(s.read("n2").unwrap(), "牛乳");
        assert_eq!(s.read("n1").unwrap(), "パン");
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";

    #[test]
    fn 画像を置く_読む() {
        let (_d, s) = store();
        let a = s.save_image(PNG).unwrap();
        let b = s.save_image(PNG).unwrap();
        assert!(a != b && a.starts_with("fusen-") && a.ends_with(".png"));
        assert_eq!(s.read_image(&a).unwrap(), PNG);
        assert!(s.save_image(b"<svg onload=x>").is_err());
        assert!(s.save_image(&[PNG, &vec![0; MAX_IMAGE]].concat()).is_err());
        for bad in ["../notes.json", "..\\x.png", "a/b.png", "C:x.png", ".x.png", "x.svg", "x.png.exe", ".png", ""] {
            assert!(s.read_image(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn 画像だけの行は題名にしない() {
        assert_eq!(title_of("![画像](images/a.png)\n\n# 会議"), "会議");
        assert_eq!(title_of("![画像](images/a.png) 図"), "図");
        assert_eq!(title_of("![画像](images/a.png)"), "");
        assert_eq!(title_of("すごい![ だけ"), "すごい![ だけ");
    }

    #[test]
    fn 保存場所を変えると_画像も移る() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        new(&mut s, "n2");
        let (a, b, c) = (s.save_image(PNG).unwrap(), s.save_image(PNG).unwrap(), s.save_image(PNG).unwrap());
        fs::write(s.notes_dir().join(IMAGES).join("mine.png"), PNG).unwrap();
        s.write("n1", &format!("![](images/{a}) ![](images/mine.png) ![](images/ない.png)")).unwrap();
        s.write("n2", &format!("![](images/{b})")).unwrap();
        s.delete("n2").unwrap();
        let old = s.notes_dir();
        let to = dir.path().join("新しい場所");
        s.move_to(&to).unwrap();
        for (name, left) in [(&a[..], false), (&b, false), ("mine.png", true)] {
            assert!(to.join(IMAGES).join(name).exists(), "{name}");
            assert_eq!(old.join(IMAGES).join(name).exists(), left, "{name}");
        }
        assert!(!to.join(IMAGES).join(&c).exists()); // どこにも貼っていないものは移さない
        // 空にすると、消した付箋の画像だけが消える
        s.empty_trash(false).unwrap();
        assert!(!to.join(IMAGES).join(&b).exists());
        assert!(to.join(IMAGES).join(&a).exists());
    }

    #[test]
    fn 移す先に違う画像があれば_移さない() {
        let (dir, mut s) = store();
        new(&mut s, "n1");
        let a = s.save_image(PNG).unwrap();
        s.write("n1", &format!("![](images/{a})")).unwrap();
        let to = dir.path().join("to");
        fs::create_dir_all(to.join(IMAGES)).unwrap();
        fs::write(to.join(IMAGES).join(&a), b"other").unwrap();
        assert!(s.move_to(&to).is_err());
        assert_eq!(fs::read(to.join(IMAGES).join(&a)).unwrap(), b"other");
        assert!(s.read("n1").is_ok() && s.read_image(&a).is_ok());
        assert_eq!(fs::read_dir(&to).unwrap().count(), 1);
    }

    #[test]
    fn 画像の名前は大文字でも拾う() {
        assert_eq!(image_refs("![a](Images/fusen-1.png) ![b](IMAGES/x.PNG) ![c](images/../a.png)"), ["fusen-1.png", "x.PNG"]);
    }

    #[test]
    fn ほかの_md_が貼っている画像は消さない() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        let (a, b, c) = (s.save_image(PNG).unwrap(), s.save_image(PNG).unwrap(), s.save_image(PNG).unwrap());
        s.write("n1", &format!("![](images/{a}) ![](images/{b}) ![](images/{c})")).unwrap();
        s.delete("n1").unwrap();
        let dir = s.notes_dir();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("メモ.md"), format!("![](../images/{a})")).unwrap();
        // 同期フォルダのとき（keep_images）は消さない
        s.empty_trash(true).unwrap();
        assert!(dir.join(IMAGES).join(&b).exists());
        new(&mut s, "n2");
        s.write("n2", &format!("![](images/{a}) ![](images/{b}) ![](images/{c})")).unwrap();
        s.delete("n2").unwrap();
        s.empty_trash(false).unwrap();
        assert!(dir.join(IMAGES).join(&a).exists()); // 下のフォルダの .md が貼っている
        assert!(!dir.join(IMAGES).join(&b).exists());
        // 読めない .md があれば、1枚も消さない
        let c = s.save_image(PNG).unwrap();
        new(&mut s, "n3");
        s.write("n3", &format!("![](images/{c})")).unwrap();
        s.delete("n3").unwrap();
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("sub").join("メモ.md")).unwrap()
        };
        s.empty_trash(false).unwrap();
        assert!(dir.join(IMAGES).join(&c).exists());
        drop(held);
    }

    #[test]
    fn 大きすぎる画像は読まない() {
        let (_d, s) = store();
        let dir = s.images_dir().unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("big.png"), vec![0u8; MAX_IMAGE + 1]).unwrap();
        assert!(s.read_image("big.png").is_err());
    }

    #[test]
    fn ないボードには貼らない() {
        let (_d, mut s) = store();
        let mut m = NoteMeta::new("n1");
        m.board = Some("ない".into());
        assert_eq!(s.create(m).unwrap().board, None);
    }

    #[test]
    fn 画像の縦横を読み_大きすぎるものを断る() {
        let png = |w: u32, h: u32| [&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R'][..], &w.to_be_bytes(), &h.to_be_bytes()].concat();
        assert_eq!(image_size(&png(3, 2)), Some((3, 2)));
        assert!(check_image(&png(100, 100)).is_ok());
        assert!(check_image(&png(20_000, 10)).is_err());
        assert!(check_image(&png(10_000, 10_000)).is_err());
        assert!(check_image(&png(0, 5)).is_err());
        assert_eq!(image_size(b"GIF89a\x05\x00\x07\x00"), Some((5, 7)));
        let jpg = [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8][..], &[0, 9], &[0, 12], &[3]].concat();
        assert_eq!(image_size(&jpg), Some((12, 9)));
        assert_eq!(image_size(&[0xff, 0xd8, 0xff, 0xe0, 0, 4]), None);
        let webp = |kind: &[u8], rest: &[u8]| [&b"RIFF\0\0\0\0WEBP"[..], kind, &[0; 4], rest].concat();
        assert_eq!(image_size(&webp(b"VP8X", &[0, 0, 0, 0, 9, 0, 0, 4, 0, 0])), Some((10, 5)));
        assert_eq!(image_size(&webp(b"VP8 ", &[0, 0, 0, 0x9d, 0x01, 0x2a, 3, 0, 4, 0])), Some((3, 4)));
        // 本物の PNG（アプリのアイコン）
        let icon = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/icons/32x32.png")).unwrap();
        assert_eq!(image_size(&icon), Some((32, 32)));
    }

    #[test]
    fn リンクになっている_md_と画像は使わない() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        let outside = s.notes_dir().parent().unwrap().join("外.md");
        fs::write(&outside, "外のファイル").unwrap();
        let link = s.notes_dir().join(&s.get("n1").unwrap().file.clone());
        fs::remove_file(&link).ok();
        if std::os::windows::fs::symlink_file(&outside, &link).is_err() {
            return; // シンボリックリンクを作る権限がない環境では試せない
        }
        assert!(s.read("n1").is_err());
    }

    #[test]
    fn 大きすぎる_md_は読まない() {
        let (_d, mut s) = store();
        new(&mut s, "n1");
        let path = s.notes_dir().join(&s.get("n1").unwrap().file.clone());
        fs::write(&path, vec![b'a'; MAX_MD as usize + 1]).unwrap();
        assert!(s.read("n1").is_err());
    }
}
