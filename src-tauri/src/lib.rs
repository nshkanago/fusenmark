mod ai;
mod boardwin;
pub mod mcp;
mod settings;
mod store;
mod sync;

use serde::Serialize;
use settings::{to_accelerator, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use store::{
    BoardMeta, NoteMeta, Store, TrashItem, BOARD_FOLDED_HEIGHT, BOARD_MIN_HEIGHT, BOARD_MIN_WIDTH, MIN_HEIGHT, MIN_WIDTH,
};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;

struct AppState(Mutex<Store>);
struct SettingsState {
    app_dir: PathBuf,
    settings: Mutex<Settings>,
}
/// トレイのメニューの項目（キーを変えたら文字を直す）
struct TrayItems(Mutex<Option<(MenuItem<Wry>, MenuItem<Wry>)>>);

const SETTINGS_LABEL: &str = "settings";

const PREFIX: &str = "note-";
const BOARD_PREFIX: &str = "board-";

/// 窓の通知（boardwin）から使う
static APP: OnceLock<AppHandle> = OnceLock::new();

/// 多すぎて付箋にしなかった .md の数（設定画面で知らせる）
static TOO_MANY: AtomicUsize = AtomicUsize::new(0);

/// トレイの「終了」を押した（付箋をすべて保存して閉じたら、アプリも終える）
static QUITTING: AtomicBool = AtomicBool::new(false);

/// 登録できたキーの番号（0 は登録できていない）。押されたキーをこれで見分ける
static NEW_KEY_ID: AtomicU32 = AtomicU32::new(0);
static TOGGLE_KEY_ID: AtomicU32 = AtomicU32::new(0);

/// Ctrl+Alt+N で最後に付箋を作った時刻（ミリ秒）。押し続け・連打で何枚もできないようにする
static LAST_SHORTCUT_MS: AtomicU64 = AtomicU64::new(0);
/// Ctrl+Alt+H（すべて表示／隠す）を最後に受け付けた時刻
static LAST_TOGGLE_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 前に受け付けてから 500ms 以上たっていれば受け付ける
fn accept_shortcut(now: u64, last: &AtomicU64) -> bool {
    let prev = last.load(Ordering::SeqCst);
    if now.saturating_sub(prev) < 500 {
        return false;
    }
    last.compare_exchange(prev, now, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}

/// どこかで落ちてロックが汚れても、ほかの付箋の保存は続けられるようにする
fn lock(state: &AppState) -> MutexGuard<'_, Store> {
    state.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// リンクとして開いてよい URL か（http・https・mailto だけ。空白・制御文字・長すぎるものは断る）
fn checked_url(url: &str) -> Option<&str> {
    let url = url.trim();
    if url.is_empty() || url.len() > 2048 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    // 引用符・バックスラッシュ・山かっこは、受け取る側のアプリが引数を読み違えることがあるので断る
    if url.chars().any(|c| matches!(c, '"' | '\\' | '<' | '>' | '`')) {
        return None;
    }
    let parsed = tauri::Url::parse(url).ok()?;
    let ok = match parsed.scheme() {
        "http" | "https" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "mailto" => url.len() > 7,
        _ => false,
    };
    ok.then_some(url)
}

/// 付箋のウィンドウが、アプリの画面以外へ移らないようにする
fn is_app_url(url: &tauri::Url) -> bool {
    url.scheme() == "tauri"
        || matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost") && url.port().is_none()
}

fn note_id(window: &WebviewWindow) -> Result<String, String> {
    window
        .label()
        .strip_prefix(PREFIX)
        .map(str::to_string)
        .ok_or_else(|| "付箋のウィンドウではありません".to_string())
}

fn board_id(window: &WebviewWindow) -> Result<String, String> {
    window
        .label()
        .strip_prefix(BOARD_PREFIX)
        .map(str::to_string)
        .ok_or_else(|| "ボードのウィンドウではありません".to_string())
}

/// 設定のコマンドは設定のウィンドウからしか呼べない
fn settings_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == SETTINGS_LABEL { Ok(()) } else { Err("設定のウィンドウではありません".into()) }
}

fn settings(app: &AppHandle) -> Settings {
    app.state::<SettingsState>().settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn new_id() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("n{ms}")
}

/// 付箋の窓を出す。Windows は出し直すとタスクバーのボタンを作り直すので、設定に合わせ直す
fn show_note(app: &AppHandle, w: &WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_skip_taskbar(!settings(app).taskbar);
    let _ = w.set_focus();
}

fn open_window(app: &AppHandle, meta: &NoteMeta) -> tauri::Result<WebviewWindow> {
    open_window_with(app, meta, true)
}

/// focus が false なら、今使っているほかの窓から入力を奪わずに開く
fn open_window_with(app: &AppHandle, meta: &NoteMeta, focus: bool) -> tauri::Result<WebviewWindow> {
    let label = format!("{PREFIX}{}", meta.id);
    // たたんだボードに貼ってある付箋は、隠したままにする
    let board = lock(&app.state::<AppState>()).board_of(&meta.id).cloned();
    let hidden = board.as_ref().is_some_and(|b| b.folded);
    if let Some(w) = app.get_webview_window(&label) {
        if !hidden {
            show_note(app, &w);
        }
        return Ok(w);
    }
    let mut b = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("付箋")
        .inner_size(meta.width, meta.height)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
        .decorations(false)
        // 設定でオンなら、タスクバーに出す（出さないと、ほかのウィンドウの裏に隠れたとき見失いやすい）
        .skip_taskbar(!settings(app).taskbar)
        .always_on_top(board.as_ref().map_or(meta.on_top, |b| b.on_top))
        .visible(!hidden)
        .focused(focus)
        // 透過を効かせるため、ウィンドウの下地を透明にする（色は画面の CSS で塗る）
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        // 画像を落として貼れるように、窓ではなく画面で受ける
        .disable_drag_drop_handler()
        .on_navigation(is_app_url);
    if let (Some(x), Some(y)) = (meta.x, meta.y) {
        b = b.position(x, y);
    }
    let w = b.build()?;
    watch(app, &w, boardwin::Kind::Note);
    if let Some(b) = board {
        link(app, &meta.id, Some(&b.id));
    }
    Ok(w)
}

// ---- ボード（付箋を貼る台紙） ----

fn hwnd(w: &WebviewWindow) -> Option<isize> {
    w.hwnd().ok().map(|h| h.0 as isize)
}

/// 窓の通知を受け始める（窓を作った、メインの糸で行う）
fn watch(app: &AppHandle, w: &WebviewWindow, kind: boardwin::Kind) {
    if let Some(h) = hwnd(w) {
        let _ = app.run_on_main_thread(move || boardwin::install(h, kind));
    }
}

fn note_window(app: &AppHandle, id: &str) -> Option<WebviewWindow> {
    app.get_webview_window(&format!("{PREFIX}{id}"))
}

fn board_window(app: &AppHandle, id: &str) -> Option<WebviewWindow> {
    app.get_webview_window(&format!("{BOARD_PREFIX}{id}"))
}

/// 付箋の窓の持ち主を、貼ったボードにする（None で外す）
fn link(app: &AppHandle, note: &str, board: Option<&str>) {
    let Some(n) = note_window(app, note).as_ref().and_then(hwnd) else { return };
    let owner = match board {
        Some(b) => match board_window(app, b).as_ref().and_then(hwnd) {
            Some(h) => Some(h),
            None => return,
        },
        None => None,
    };
    boardwin::set_owner(n, owner);
}

/// 付箋をボードに貼る・はがす
fn attach(app: &AppHandle, note: &str, board: Option<&str>) -> Result<(), String> {
    let (own_top, board_top) = {
        let state = app.state::<AppState>();
        let mut s = lock(&state);
        s.set_note_board(note, board)?;
        (s.get(note).is_some_and(|n| n.on_top), s.board_of(note).map(|b| b.on_top))
    };
    link(app, note, board);
    if let Some(w) = note_window(app, note) {
        // 貼っている間は、最前面かどうかをボードに合わせる（持ち主と違うと、一緒に前に出なくなるため）
        let _ = w.set_always_on_top(board_top.unwrap_or(own_top));
        if board.is_none() {
            let _ = w.set_skip_taskbar(!settings(app).taskbar);
        }
        let _ = w.emit_to(w.label(), "board-changed", board.is_some());
    }
    Ok(())
}

/// 付箋を動かし終えた：真ん中がボードの上にあれば貼り、なければはがす。
/// 窓の通知の中から呼ばれるので、別の糸で調べる
fn note_dropped(h: isize) {
    std::thread::spawn(move || {
        let Some(app) = APP.get() else { return };
        if QUITTING.load(Ordering::SeqCst) {
            return;
        }
        let Some(w) = note_windows(app).into_iter().find(|w| hwnd(w) == Some(h)) else { return };
        let Ok(id) = note_id(&w) else { return };
        let Some(at) = boardwin::rect(h).map(|r| r.center()) else { return };
        let (now, boards) = {
            let state = app.state::<AppState>();
            let s = lock(&state);
            (s.board_of(&id).map(|b| b.id.clone()), s.boards().to_vec())
        };
        let under = |b: &&BoardMeta| {
            !b.folded
                && board_window(app, &b.id).is_some_and(|w| {
                    w.is_visible().unwrap_or(false) && hwnd(&w).and_then(boardwin::rect).is_some_and(|r| r.contains(at))
                })
        };
        // ボードが重なっているときは、今貼ってあるボード、なければ新しいボード
        let hits: Vec<&BoardMeta> = boards.iter().filter(under).collect();
        let next = hits.iter().find(|b| Some(&b.id) == now.as_ref()).or(hits.last()).map(|b| b.id.clone());
        if next != now {
            if let Err(e) = attach(app, &id, next.as_deref()) {
                eprintln!("ボードに貼れませんでした: {e}");
            }
        }
    });
}

fn open_board(app: &AppHandle, meta: &BoardMeta) -> tauri::Result<WebviewWindow> {
    let label = format!("{BOARD_PREFIX}{}", meta.id);
    if let Some(w) = app.get_webview_window(&label) {
        show_note(app, &w);
        return Ok(w);
    }
    let (min_h, h) = if meta.folded { (BOARD_FOLDED_HEIGHT, BOARD_FOLDED_HEIGHT) } else { (BOARD_MIN_HEIGHT, meta.height) };
    let mut b = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("board.html".into()))
        .title(if meta.title.is_empty() { "ボード" } else { &meta.title })
        .inner_size(meta.width, h)
        .min_inner_size(BOARD_MIN_WIDTH, min_h)
        .decorations(false)
        .maximizable(false)
        .skip_taskbar(!settings(app).taskbar)
        .always_on_top(meta.on_top)
        .on_navigation(is_app_url);
    b = match (meta.x, meta.y) {
        (Some(x), Some(y)) => b.position(x, y),
        _ => b.center(),
    };
    let w = b.build()?;
    watch(app, &w, boardwin::Kind::Board);
    Ok(w)
}

fn create_board(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let mut id = format!("b{}", now_ms());
    while lock(&state).board(&id).is_some() {
        id.push('0');
    }
    let meta = lock(&state).create_board(BoardMeta::new(&id))?;
    if let Err(e) = open_board(app, &meta) {
        let _ = lock(&state).delete_board(&meta.id);
        return Err(e.to_string());
    }
    Ok(())
}

/// ボードに貼ってある付箋の窓
fn notes_on(app: &AppHandle, board: &str) -> Vec<WebviewWindow> {
    let ids = lock(&app.state::<AppState>()).notes_on(board);
    ids.iter().filter_map(|id| note_window(app, id)).collect()
}

/// ボードを、貼ってある付箋ごと隠す（✕・Alt+F4。消さない）
fn hide_board(app: &AppHandle, id: &str) {
    for w in notes_on(app, id) {
        let _ = w.hide();
    }
    if let Some(w) = board_window(app, id) {
        let _ = w.hide();
    }
}

/// マウスの位置と、マウスのある画面の使える範囲（論理 px）
fn screen_info(app: &AppHandle) -> (Option<(f64, f64)>, Option<(f64, f64, f64, f64)>) {
    let cur = app.cursor_position().ok();
    let mon = cur
        .and_then(|c| app.monitor_from_point(c.x, c.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = mon else { return (None, None) };
    let f = m.scale_factor();
    let wa = m.work_area();
    let area = (
        wa.position.x as f64 / f,
        wa.position.y as f64 / f,
        wa.size.width as f64 / f,
        wa.size.height as f64 / f,
    );
    (cur.map(|c| (c.x / f, c.y / f)), Some(area))
}

/// 設定に合わせた、新しい付箋の窓の情報。prev は「前の付箋の少し右下」の基にする位置
fn new_meta(app: &AppHandle, prev: Option<(f64, f64)>) -> NoteMeta {
    let st = settings(app);
    let mut id = new_id();
    {
        let state = app.state::<AppState>();
        let s = lock(&state);
        while s.get(&id).is_some() {
            id.push('0');
        }
    }
    let mut m = NoteMeta::new(&id);
    m.color = st.color.clone();
    m.opacity = st.opacity;
    m.width = st.width;
    m.height = st.height;
    m.on_top = st.on_top;
    let prev = prev.or_else(|| {
        let state = app.state::<AppState>();
        let s = lock(&state);
        s.notes().iter().rev().find_map(|n| n.x.zip(n.y))
    });
    let (cursor, area) = screen_info(app);
    if let Some(area) = area {
        if let Some((x, y)) = settings::place(&st.position, (m.width, m.height), area, cursor, prev) {
            m.x = Some(x);
            m.y = Some(y);
        }
    }
    m
}

/// 作った付箋の id を返す
fn create_note(app: &AppHandle, prev: Option<(f64, f64)>) -> Result<String, String> {
    add_note(app, new_meta(app, prev))
}

fn add_note(app: &AppHandle, meta: NoteMeta) -> Result<String, String> {
    let state = app.state::<AppState>();
    let meta = lock(&state).create(meta)?;
    if let Err(e) = open_window(app, &meta) {
        // ウィンドウを開けなかったら、作ったばかりの空の付箋を残さない
        let _ = lock(&state).delete(&meta.id);
        return Err(e.to_string());
    }
    Ok(meta.id)
}

/// キー・トレイから新しい付箋を作る。作れなければ（保存場所が見つからないなど）、知らせの出る設定画面を開く
fn create_note_or_explain(app: &AppHandle) {
    if let Err(e) = create_note(app, None) {
        eprintln!("新しい付箋を作れませんでした: {e}");
        let _ = open_settings(app);
    }
}

/// 閉じた付箋も含めて、保存してある付箋をすべて開く
fn show_all(app: &AppHandle) {
    let (boards, notes) = {
        let state = app.state::<AppState>();
        let s = lock(&state);
        (s.boards().to_vec(), s.notes().to_vec())
    };
    // 付箋より先にボードを開く（あとから開くと、貼ってある付箋をつなげない）
    for b in &boards {
        if let Err(e) = open_board(app, b) {
            eprintln!("ボードを開けませんでした: {e}");
        }
    }
    // フォルダの .md を付箋にする設定なら、ほかの端末で消された付箋は出さない（戻れば見張りが開く）
    let adopt = settings(app).adopt;
    for n in &notes {
        if adopt && lock(&app.state::<AppState>()).file_missing(&n.id) {
            continue;
        }
        if let Err(e) = open_window(app, n) {
            eprintln!("付箋を開けませんでした: {e}");
        }
    }
}

/// 入力を奪わずに付箋を開く。開いていれば、ファイルを読み直させる
fn open_quietly(app: &AppHandle, id: &str) {
    if let Some(w) = note_window(app, id) {
        let _ = w.emit_to(w.label(), "file-changed", ());
        return;
    }
    let Some(meta) = lock(&app.state::<AppState>()).get(id).cloned() else { return };
    if let Err(e) = open_window_with(app, &meta, false) {
        eprintln!("付箋を開けませんでした: {e}");
    }
}

/// 保存場所のフォルダを見張る（別の端末との同期・ほかのアプリでの変更）
fn watch_folder(app: &AppHandle) {
    let mut watch = sync::Watch::default();
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if QUITTING.load(Ordering::SeqCst) {
            return;
        }
        let state = app.state::<AppState>();
        let (dir, notes) = {
            let s = lock(&state);
            (s.notes_dir(), s.notes().iter().map(|n| (n.id.clone(), n.file.clone())).collect::<Vec<_>>())
        };
        let acts = watch.tick(&dir, &notes, settings(app).adopt);
        TOO_MANY.store(watch.too_many, Ordering::SeqCst);
        let mut made = 0;
        for act in acts {
            match act {
                sync::Act::Back => {
                    let _ = app.emit("notes-dir-changed", ());
                }
                sync::Act::Changed(id) => {
                    if let Some(w) = note_window(app, &id) {
                        let _ = w.emit_to(w.label(), "file-changed", ());
                    }
                }
                sync::Act::Gone(id) => {
                    if let Some(w) = note_window(app, &id) {
                        let _ = w.emit_to(w.label(), "file-gone", ());
                    }
                }
                sync::Act::Return(id) => open_quietly(app, &id),
                sync::Act::Relink(id, file) => {
                    let res = lock(&state).relink(&id, &file);
                    match res {
                        Ok(()) => open_quietly(app, &id),
                        Err(e) => eprintln!("付箋をつなぎ直せませんでした: {e}"),
                    }
                }
                sync::Act::Adopt(file) => {
                    let mut meta = new_meta(app, None);
                    // 「画面の中央」などでは全部同じ場所に重なるので、少しずつずらす
                    if made > 0 && settings(app).position != "cascade" {
                        let d = (made % 10) as f64 * 24.0;
                        meta.x = meta.x.map(|x| x + d);
                        meta.y = meta.y.map(|y| y + d);
                    }
                    let res = lock(&state).adopt(&file, meta);
                    match res {
                        Ok(m) => {
                            made += 1;
                            open_quietly(app, &m.id);
                        }
                        Err(e) => eprintln!("付箋にできませんでした: {e}"),
                    }
                }
            }
        }
    }
}

fn note_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(PREFIX))
        .map(|(_, w)| w)
        .collect()
}

/// 付箋とボードの窓
fn all_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(PREFIX) || label.starts_with(BOARD_PREFIX))
        .map(|(_, w)| w)
        .collect()
}

/// 見えている付箋が1枚でもあればすべて隠し、なければ（閉じた付箋も含めて）すべて出す。
/// 隠すだけなので、書きかけの中身や編集の途中はそのまま残る。
fn toggle_all(app: &AppHandle) {
    let visible: Vec<_> = all_windows(app)
        .into_iter()
        .filter(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        .collect();
    if visible.is_empty() {
        show_all(app);
    } else {
        for w in visible {
            let _ = w.hide();
        }
    }
}

/// 設定のウィンドウを開く（開いていれば前に出す）
fn open_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window(SETTINGS_LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        return w.set_focus();
    }
    WebviewWindowBuilder::new(app, SETTINGS_LABEL, WebviewUrl::App("settings.html".into()))
        .title("Fusenmark の設定")
        .inner_size(660.0, 740.0)
        .min_inner_size(420.0, 400.0)
        .center()
        .on_navigation(is_app_url)
        .build()?;
    Ok(())
}

/// キーを登録し直す。登録できたかを（新しい付箋, すべて表示／隠す）で返し、トレイの文字も直す
fn register_keys(app: &AppHandle, st: &Settings) -> (bool, bool) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let reg = |key: &str, slot: &AtomicU32| -> bool {
        let ok = to_accelerator(key)
            .parse::<Shortcut>()
            .ok()
            .filter(|s| gs.register(*s).is_ok())
            .map(|s| slot.store(s.id(), Ordering::SeqCst))
            .is_some();
        if !ok {
            slot.store(0, Ordering::SeqCst);
        }
        ok
    };
    let new_ok = reg(&st.key_new, &NEW_KEY_ID);
    let toggle_ok = reg(&st.key_toggle, &TOGGLE_KEY_ID);
    if let Some((new_item, toggle_item)) = app.state::<TrayItems>().0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = new_item.set_text(if new_ok { format!("新しい付箋（{}）", st.key_new) } else { "新しい付箋".into() });
        let _ = toggle_item.set_text(if toggle_ok { format!("すべて表示／隠す（{}）", st.key_toggle) } else { "すべて表示／隠す".into() });
    }
    (new_ok, toggle_ok)
}

/// 付箋をすべて閉じてから終える。各付箋は閉じる前に中身を保存する（main.js の onCloseRequested）。
fn quit(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    let _ = lock(&app.state::<AppState>()).flush();
    let windows: Vec<_> = app.webview_windows().into_values().collect();
    if windows.is_empty() {
        app.exit(0);
        return;
    }
    // ボードの窓が先に壊れると、貼ってある付箋が保存する前に壊れるので、先に外す
    for h in note_windows(app).iter().filter_map(hwnd) {
        boardwin::set_owner(h, None);
    }
    for w in windows {
        let _ = w.close();
    }
    // 付箋が応えないときの保険（保存は普通 1 秒もかからない）
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        handle.exit(0);
    });
}

/// 付箋の画面に渡す、文字の設定
#[derive(Serialize, Clone)]
struct TextStyle {
    font: String,
    font_size: f64,
}

fn text_style(st: &Settings) -> TextStyle {
    TextStyle { font: st.font.clone(), font_size: st.font_size }
}

#[derive(Serialize)]
struct NoteData {
    content: String,
    meta: NoteMeta,
    style: TextStyle,
    /// ボードに貼ってある
    on_board: bool,
}

#[tauri::command]
fn load_note(window: WebviewWindow, app: AppHandle, state: tauri::State<AppState>) -> Result<NoteData, String> {
    let id = note_id(&window)?;
    let s = lock(&state);
    let meta = s.get(&id).cloned().ok_or("ない付箋です")?;
    Ok(NoteData { content: s.read(&id)?, meta, style: text_style(&settings(&app)), on_board: s.board_of(&id).is_some() })
}

#[tauri::command]
fn save_note(
    window: WebviewWindow,
    app: AppHandle,
    state: tauri::State<AppState>,
    content: String,
    base: String,
    settled: bool,
) -> Result<bool, String> {
    let id = note_id(&window)?;
    // base は、画面が最後に読んだ・書いた中身。ファイルがそこから変わっていたら、外の中身を別の付箋に分ける
    let conflict = lock(&state).has_conflict(&id, &base, &content)?;
    let copy = conflict.then(|| new_meta(&app, None));
    let mut s = lock(&state);
    let kept = s.save(&id, &base, &content, copy)?;
    // ファイル名を題名に合わせるのは、書き終えたときだけ（打っている途中の題名で何度も変えると、同期ソフトが途中の名前を拾うため）。
    // 変えられなくても中身は保存できているので、失敗は知らせない
    if settled {
        if let Err(e) = s.settle_name(&id, &content) {
            eprintln!("ファイル名を変えられませんでした: {e}");
        }
    }
    drop(s);
    let split = kept.is_some();
    if let Some(m) = kept {
        // 窓を作るのは別の糸から（コマンドの中で作ると空白のまま固まるため）
        std::thread::spawn(move || open_quietly(&app, &m.id));
    }
    Ok(split)
}

/// ほかの端末で消された付箋の窓を閉じる（付箋の一覧には残し、ファイルが戻ったら開く）
#[tauri::command]
fn close_gone(window: WebviewWindow, state: tauri::State<AppState>) -> Result<(), String> {
    let id = note_id(&window)?;
    let missing = lock(&state).file_missing(&id);
    if missing { window.destroy().map_err(|e| e.to_string()) } else { Ok(()) }
}

/// 貼られた画像を置き、名前を返す
#[tauri::command]
fn save_image(window: WebviewWindow, state: tauri::State<AppState>, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    note_id(&window)?;
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else { return Err("画像が届いていません".into()) };
    // 大きいファイルの読み書きの間、ほかの付箋の保存を待たせないよう、ロックは場所を調べる間だけ持つ
    let dir = lock(&state).images_dir()?;
    store::save_image_in(&dir, data)
}

#[tauri::command]
fn load_image(window: WebviewWindow, state: tauri::State<AppState>, name: String) -> Result<tauri::ipc::Response, String> {
    note_id(&window)?;
    let dir = lock(&state).images_dir()?;
    Ok(tauri::ipc::Response::new(store::read_image_in(&dir, &name)?))
}

/// タイトル欄の文字を変える（ファイル名も合わせる）。整えた文字を返す
#[tauri::command]
fn set_title(window: WebviewWindow, state: tauri::State<AppState>, title: String) -> Result<String, String> {
    let id = note_id(&window)?;
    lock(&state).set_title(&id, &title)
}

#[tauri::command]
fn set_color(window: WebviewWindow, state: tauri::State<AppState>, color: String) -> Result<(), String> {
    let id = note_id(&window)?;
    lock(&state).update_meta(&id, None, None, Some(&color), None)?;
    Ok(())
}

#[tauri::command]
fn set_on_top(window: WebviewWindow, state: tauri::State<AppState>, on_top: bool) -> Result<(), String> {
    let id = note_id(&window)?;
    lock(&state).update_meta(&id, None, None, None, Some(on_top))?;
    window.set_always_on_top(on_top).map_err(|e| e.to_string())
}

/// 登録できている「新しい付箋」のキー（できていなければ null）
#[tauri::command]
fn shortcut_key(app: AppHandle) -> Option<String> {
    (NEW_KEY_ID.load(Ordering::SeqCst) != 0).then(|| settings(&app).key_new)
}

#[tauri::command]
fn set_opacity(window: WebviewWindow, state: tauri::State<AppState>, opacity: f64) -> Result<(), String> {
    let id = note_id(&window)?;
    lock(&state).set_opacity(&id, opacity)?;
    Ok(())
}

/// 付箋ごとの文字の大きさ（null で設定の大きさに戻す）
#[tauri::command]
fn set_font_size(window: WebviewWindow, state: tauri::State<AppState>, size: Option<f64>) -> Result<Option<f64>, String> {
    let id = note_id(&window)?;
    Ok(lock(&state).set_font_size(&id, size)?.font_size)
}

// Windows ではウィンドウを作るコマンドを同期にすると新しいウィンドウが空白のまま固まるため async にする
#[tauri::command]
async fn new_note(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    // 付箋の窓からだけ受ける（作ってから確かめると、ほかの窓から呼ばれても付箋ができてしまう）
    let id = note_id(&window)?;
    let near = window
        .outer_position()
        .ok()
        .zip(window.scale_factor().ok())
        .map(|(p, f)| {
            let l = p.to_logical::<f64>(f);
            (l.x, l.y)
        });
    let made = create_note(&app, near)?;
    // ボードの上の付箋から作って、新しい付箋もボードの上なら、同じボードに貼る
    let board = lock(&app.state::<AppState>()).board_of(&id).map(|b| b.id.clone());
    if let Some(b) = board {
        let at = note_window(&app, &made).as_ref().and_then(hwnd).and_then(boardwin::rect).map(|r| r.center());
        let area = board_window(&app, &b).as_ref().and_then(hwnd).and_then(boardwin::rect);
        if at.zip(area).is_some_and(|(at, r)| r.contains(at)) {
            attach(&app, &made, Some(&b))?;
        }
    }
    Ok(())
}

// ---- ボードのウィンドウから呼ぶコマンド ----

#[tauri::command]
fn load_board(window: WebviewWindow, state: tauri::State<AppState>) -> Result<BoardMeta, String> {
    let id = board_id(&window)?;
    lock(&state).board(&id).cloned().ok_or_else(|| "ないボードです".into())
}

#[tauri::command]
fn set_board_title(window: WebviewWindow, state: tauri::State<AppState>, title: String) -> Result<String, String> {
    let id = board_id(&window)?;
    let b = lock(&state).update_board(&id, |b| b.title = title)?;
    let _ = window.set_title(if b.title.is_empty() { "ボード" } else { &b.title });
    Ok(b.title)
}

#[tauri::command]
fn set_board_color(window: WebviewWindow, state: tauri::State<AppState>, color: String) -> Result<(), String> {
    let id = board_id(&window)?;
    if !store::COLORS.contains(&color.as_str()) {
        return Err(format!("使えない色: {color}"));
    }
    lock(&state).update_board(&id, |b| b.color = color)?;
    Ok(())
}

/// ボードを最前面に固定する。貼ってある付箋も一緒に
#[tauri::command]
fn set_board_on_top(window: WebviewWindow, app: AppHandle, on_top: bool) -> Result<(), String> {
    let id = board_id(&window)?;
    lock(&app.state::<AppState>()).update_board(&id, |b| b.on_top = on_top)?;
    window.set_always_on_top(on_top).map_err(|e| e.to_string())?;
    for w in notes_on(&app, &id) {
        let _ = w.set_always_on_top(on_top);
    }
    Ok(())
}

/// ボードをたたむ（上のバーだけにして、貼ってある付箋を隠す）・広げる
#[tauri::command]
async fn set_board_folded(window: WebviewWindow, app: AppHandle, folded: bool) -> Result<(), String> {
    let id = board_id(&window)?;
    let f = window.scale_factor().map_err(|e| e.to_string())?;
    let width = window.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(f).width;
    // 先に覚える（たたんだ高さを、開いているときの高さとして覚えないように）
    let b = lock(&app.state::<AppState>()).update_board(&id, |b| b.folded = folded)?;
    let (min_h, h) = if folded { (BOARD_FOLDED_HEIGHT, BOARD_FOLDED_HEIGHT) } else { (BOARD_MIN_HEIGHT, b.height) };
    let e = |e: tauri::Error| e.to_string();
    window.set_min_size(Some(LogicalSize::new(BOARD_MIN_WIDTH, min_h))).map_err(e)?;
    window.set_size(LogicalSize::new(width, h)).map_err(e)?;
    if folded {
        for w in notes_on(&app, &id) {
            let _ = w.hide();
        }
    } else {
        // 一度も開いていない（たたんだまま起動した・✕ で閉じた）付箋も開く
        open_notes_on(&app, &id);
    }
    Ok(())
}

fn open_notes_on(app: &AppHandle, board: &str) {
    let notes: Vec<NoteMeta> = {
        let state = app.state::<AppState>();
        let s = lock(&state);
        s.notes_on(board).iter().filter_map(|n| s.get(n).cloned()).collect()
    };
    for n in &notes {
        if let Err(e) = open_window(app, n) {
            eprintln!("付箋を開けませんでした: {e}");
        }
    }
}

/// ボードの ＋：ボードの上に新しい付箋を作って貼る
#[tauri::command]
async fn new_note_on_board(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    let id = board_id(&window)?;
    let f = window.scale_factor().map_err(|e| e.to_string())?;
    let at = window.outer_position().map_err(|e| e.to_string())?.to_logical::<f64>(f);
    let size = window.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(f);
    let mut meta = new_meta(&app, None);
    // 枚数ぶん少しずつずらし、ボードからはみ出さない大きさにする
    let step = (lock(&app.state::<AppState>()).notes_on(&id).len() % 6) as f64 * 24.0;
    meta.x = Some(at.x + 16.0 + step);
    meta.y = Some(at.y + 48.0 + step);
    meta.width = meta.width.min(size.width - 32.0);
    meta.height = meta.height.min(size.height - 64.0);
    let made = add_note(&app, meta)?;
    attach(&app, &made, Some(&id))
}

#[tauri::command]
async fn close_board(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    hide_board(&app, &board_id(&window)?);
    Ok(())
}

/// ボードを消す。貼ってある付箋は残す
#[tauri::command]
async fn delete_board(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    let id = board_id(&window)?;
    let state = app.state::<AppState>();
    // 窓の持ち主を先に外す（ボードの窓と一緒に付箋の窓が壊れないように）。消せなかったらつなぎ直す
    let on = lock(&state).notes_on(&id);
    for n in &on {
        link(&app, n, None);
    }
    let deleted = lock(&state).delete_board(&id);
    if let Err(e) = deleted {
        for n in &on {
            link(&app, n, Some(&id));
        }
        return Err(e);
    }
    for n in &on {
        let Some(meta) = lock(&state).get(n).cloned() else { continue };
        if let Ok(w) = open_window(&app, &meta) {
            let _ = w.set_always_on_top(meta.on_top);
            let _ = w.emit_to(w.label(), "board-changed", false);
        }
    }
    window.destroy().map_err(|e| e.to_string())
}

/// 付箋から新しいボードを作る（Ctrl+Shift+B）
#[tauri::command]
async fn new_board(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    note_id(&window)?;
    create_board(&app)
}

#[tauri::command]
fn delete_note(window: WebviewWindow, state: tauri::State<AppState>) -> Result<(), String> {
    let id = note_id(&window)?;
    lock(&state).delete(&id)?;
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    let url = checked_url(&url).ok_or("開けないリンクです")?;
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// 付箋の上の Ctrl+, で設定を開く
#[tauri::command]
async fn show_settings(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    note_id(&window)?;
    open_settings(&app).map_err(|e| e.to_string())
}

// ---- 設定のウィンドウから呼ぶコマンド ----

#[derive(Serialize)]
struct SettingsView {
    settings: Settings,
    notes_dir: String,
    is_default_dir: bool,
    /// 今の保存場所が見つからない
    dir_missing: bool,
    /// 保存場所を変えたとき移す付箋の数
    note_count: usize,
    default_dir: String,
    /// まだ付箋にしていない .md の数
    adopt_count: usize,
    adopt_max: usize,
    /// 多すぎて付箋にしていない .md の数（0 ならなし）
    too_many: usize,
    autostart: bool,
    /// AI（Claude Code）につなぐときのコマンド
    mcp_command: String,
    key_new_ok: bool,
    key_toggle_ok: bool,
}

fn settings_view(app: &AppHandle) -> SettingsView {
    let st = settings(app);
    let (dir, default_dir, dir_missing, note_count, adopt_count) = {
        let state = app.state::<AppState>();
        let s = lock(&state);
        (s.notes_dir(), s.default_notes_dir(), s.dir_missing(), s.movable_count(), s.adoptable_count())
    };
    SettingsView {
        settings: st,
        notes_dir: dir.display().to_string(),
        is_default_dir: dir == default_dir,
        dir_missing,
        note_count,
        default_dir: default_dir.display().to_string(),
        adopt_count,
        adopt_max: sync::MAX_ADOPT,
        too_many: TOO_MANY.load(Ordering::SeqCst),
        mcp_command: std::env::current_exe()
            .map(|p| format!("claude mcp add --scope user fusenmark -- \"{}\" --mcp", p.display()))
            .unwrap_or_default(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        key_new_ok: NEW_KEY_ID.load(Ordering::SeqCst) != 0,
        key_toggle_ok: TOGGLE_KEY_ID.load(Ordering::SeqCst) != 0,
    }
}

#[tauri::command]
fn get_settings(window: WebviewWindow, app: AppHandle) -> Result<SettingsView, String> {
    settings_window(&window)?;
    Ok(settings_view(&app))
}

#[tauri::command]
fn save_settings(window: WebviewWindow, app: AppHandle, settings: Settings) -> Result<SettingsView, String> {
    settings_window(&window)?;
    if !settings::valid_key(&settings.key_new) || !settings::valid_key(&settings.key_toggle) {
        return Err("キーは Ctrl・Alt・Shift・Win のうち2つ以上（Ctrl か Alt を含む）と組み合わせてください".into());
    }
    let new = settings.sanitized();
    let state = app.state::<SettingsState>();
    let old = self::settings(&app);
    if new.adopt && !old.adopt {
        let n = lock(&app.state::<AppState>()).adoptable_count();
        if n > sync::MAX_ADOPT {
            return Err(format!("フォルダに .md が {n} 枚あります。付箋として開けるのは {} 枚までです", sync::MAX_ADOPT));
        }
    }
    if new.key_new != old.key_new || new.key_toggle != old.key_toggle {
        let (a, b) = register_keys(&app, &new);
        // 変えたキーだけで判断する（変えていないキーが前から使えないだけなら、止めない）
        let failed = [(a, &new.key_new, &old.key_new), (b, &new.key_toggle, &old.key_toggle)]
            .into_iter()
            .find(|(ok, n, o)| !ok && n != o)
            .map(|(_, n, _)| n.clone());
        if let Some(which) = failed {
            register_keys(&app, &old);
            return Err(format!("{which} はほかのアプリが使用中です。別のキーにしてください（元のキーに戻しました）"));
        }
    }
    new.save(&state.app_dir)?;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = new.clone();
    if new.taskbar != old.taskbar {
        for w in all_windows(&app) {
            let _ = w.set_skip_taskbar(!new.taskbar);
        }
    }
    let _ = app.emit("settings-changed", text_style(&new));
    Ok(settings_view(&app))
}

#[tauri::command]
fn set_autostart(window: WebviewWindow, app: AppHandle, on: bool) -> Result<bool, String> {
    settings_window(&window)?;
    let al = app.autolaunch();
    if on { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
    al.is_enabled().map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Picked {
    path: String,
    /// 今と同じフォルダを選んだ
    same: bool,
}

/// 保存場所の候補を選ぶ（まだ移さない）。移す付箋の数を返す
#[tauri::command]
async fn pick_notes_dir(window: WebviewWindow, app: AppHandle) -> Result<Option<Picked>, String> {
    settings_window(&window)?;
    let current = lock(&app.state::<AppState>()).notes_dir();
    let picked = app
        .dialog()
        .file()
        .set_title("付箋を置くフォルダを選ぶ")
        .set_directory(&current)
        .set_parent(&window)
        .blocking_pick_folder();
    let Some(p) = picked else { return Ok(None) };
    let path = p.into_path().map_err(|e| e.to_string())?;
    check_target(&app, &path)?;
    let same = lock(&app.state::<AppState>()).is_current_dir(&path);
    Ok(Some(Picked { path: path.display().to_string(), same }))
}

/// 移す先として使ってよいか（アプリのフォルダそのものや trash は使わない）
fn check_target(app: &AppHandle, path: &std::path::Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("フォルダの場所が正しくありません".into());
    }
    let app_dir = &app.state::<SettingsState>().app_dir;
    let target = canon_lenient(path);
    let images = lock(&app.state::<AppState>()).notes_dir().join(store::IMAGES);
    if target == canon_lenient(app_dir)
        || target.starts_with(canon_lenient(&app_dir.join("trash")))
        || target.starts_with(canon_lenient(&images))
    {
        return Err("このフォルダは付箋の置き場所に使えません".into());
    }
    Ok(())
}

/// まだないフォルダも比べられる形にする（あるところまでを本当の場所に直し、残りをつなぐ。\\?\ の有無もそろう）
fn canon_lenient(path: &std::path::Path) -> std::path::PathBuf {
    let mut rest = Vec::new();
    let mut p = path.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&p) {
            return rest.into_iter().rev().fold(c, |acc, part| acc.join(part));
        }
        match (p.file_name().map(|n| n.to_os_string()), p.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                p = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

#[derive(Serialize)]
struct Moved {
    view: SettingsView,
    /// 移したが、元の場所から消せなかった数
    left: usize,
}

/// 保存場所を変える（path が null なら最初の場所）。今の場所が見つからないときは、移さずに場所だけ変える。
/// 枚数が多いと時間がかかるので、画面を止めないよう async にする
#[tauri::command]
async fn move_notes(window: WebviewWindow, app: AppHandle, path: Option<String>) -> Result<Moved, String> {
    settings_window(&window)?;
    let left = {
        let state = app.state::<AppState>();
        let default_dir = lock(&state).default_notes_dir();
        let target = path.map(PathBuf::from).unwrap_or(default_dir);
        check_target(&app, &target)?;
        let mut s = lock(&state);
        if s.dir_missing() {
            s.switch_dir(&target)?;
            0
        } else {
            s.move_to(&target)?.left
        }
    };
    // 読めなかった付箋に、読み直すきっかけを渡す
    let _ = app.emit("notes-dir-changed", ());
    Ok(Moved { view: settings_view(&app), left })
}

#[tauri::command]
fn open_notes_dir(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    settings_window(&window)?;
    let dir = lock(&app.state::<AppState>()).notes_dir();
    app.opener().open_path(dir.display().to_string(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_trash(window: WebviewWindow, state: tauri::State<AppState>) -> Result<Vec<TrashItem>, String> {
    settings_window(&window)?;
    Ok(lock(&state).list_trash())
}

#[tauri::command]
async fn restore_trash(window: WebviewWindow, app: AppHandle, name: String) -> Result<(), String> {
    settings_window(&window)?;
    let meta = new_meta(&app, None);
    let state = app.state::<AppState>();
    let meta = lock(&state).restore(&name, meta)?;
    open_window(&app, &meta).map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn empty_trash(window: WebviewWindow, app: AppHandle, state: tauri::State<AppState>) -> Result<usize, String> {
    settings_window(&window)?;
    let keep_images = settings(&app).adopt;
    lock(&state).empty_trash(keep_images)
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if let Some(id) = window.label().strip_prefix(BOARD_PREFIX) {
        on_board_event(window, id, event);
        return;
    }
    let Some(id) = window.label().strip_prefix(PREFIX) else { return };
    let Ok(f) = window.scale_factor() else { return };
    let state = window.app_handle().state::<AppState>();
    // 動かしている間は覚えるだけにし、notes.json へは別の糸（setup）が 0.5 秒ごとにまとめて書く
    match event {
        WindowEvent::Moved(p) => {
            let l = p.to_logical::<f64>(f);
            // 最小化中は (-32000, -32000) が来るので保存しない
            if l.x > -10000.0 && l.y > -10000.0 {
                lock(&state).set_geometry(id, Some((l.x, l.y)), None);
            }
        }
        WindowEvent::Resized(sz) => {
            if sz.width > 0 && sz.height > 0 {
                let l = sz.to_logical::<f64>(f);
                lock(&state).set_geometry(id, None, Some((l.width, l.height)));
            }
        }
        _ => {}
    }
}

fn on_board_event(window: &tauri::Window, id: &str, event: &WindowEvent) {
    let app = window.app_handle();
    let Ok(f) = window.scale_factor() else { return };
    let state = app.state::<AppState>();
    match event {
        WindowEvent::Moved(p) => {
            let l = p.to_logical::<f64>(f);
            if l.x > -10000.0 && l.y > -10000.0 {
                lock(&state).set_board_geometry(id, Some((l.x, l.y)), None);
            }
        }
        WindowEvent::Resized(sz) if sz.width > 0 && sz.height > 0 => {
            let l = sz.to_logical::<f64>(f);
            lock(&state).set_board_geometry(id, None, Some((l.width, l.height)));
        }
        // Alt+F4 など：窓を壊さず、貼ってある付箋ごと隠す
        WindowEvent::CloseRequested { api, .. } if !QUITTING.load(Ordering::SeqCst) => {
            api.prevent_close();
            let (app, id) = (app.clone(), id.to_string());
            std::thread::spawn(move || hide_board(&app, &id));
        }
        _ => {}
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // 2つ目を起動したら、新しく開かずに今の付箋をすべて出す（2つが同じ保存先を上書きし合わないため）
        // 2つ目の起動の知らせは窓の処理の途中で届くので、窓を作るのは別の糸から頼む（その場で作ると、起動が重なったときに固まった）
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let app = app.clone();
            std::thread::spawn(move || show_all(&app));
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        // どこでも効くキー：新しい付箋、すべて表示／隠す（キーは設定で変えられる）
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed || QUITTING.load(Ordering::SeqCst) {
                        return;
                    }
                    let id = shortcut.id();
                    if id == TOGGLE_KEY_ID.load(Ordering::SeqCst) && accept_shortcut(now_ms(), &LAST_TOGGLE_MS) {
                        let app = app.clone();
                        std::thread::spawn(move || toggle_all(&app));
                    } else if id == NEW_KEY_ID.load(Ordering::SeqCst) && accept_shortcut(now_ms(), &LAST_SHORTCUT_MS) {
                        let app = app.clone();
                        // ウィンドウ作りは別の糸から頼む（同じ流れで作ると空白のまま固まることがあるため）
                        std::thread::spawn(move || create_note_or_explain(&app));
                    }
                })
                .build(),
        )
        .setup(|app| {
            let _ = APP.set(app.handle().clone());
            boardwin::on_drop(note_dropped);
            let app_dir = app.path().app_data_dir()?;
            let no_settings = !app_dir.join("settings.json").exists();
            // 設定ができる前の版のデータか（Store::open が新しい置き方へ移す前に見る）
            let from_old = no_settings && app_dir.join("notes").join("notes.json").is_file();
            let store = Store::open(app_dir.clone())?;
            let st = Settings::load(&app_dir);
            if from_old {
                // 前の版ではスタートアップで自動起動していたので、引き継ぐ。初めて使う人には勝手に入れない
                if let Err(e) = app.autolaunch().enable() {
                    eprintln!("自動起動を入れられませんでした: {e}");
                }
            }
            // インストールした場所が変わっても、自動起動が古い exe を開かないように書き直す
            if !cfg!(debug_assertions) && app.autolaunch().is_enabled().unwrap_or(false) {
                let _ = app.autolaunch().enable();
            }
            if !app_dir.join("settings.json").exists() {
                let _ = st.save(&app_dir);
            }
            let empty = store.notes().is_empty() && store.boards().is_empty();
            app.manage(AppState(Mutex::new(store)));
            app.manage(SettingsState { app_dir, settings: Mutex::new(st.clone()) });
            app.manage(TrayItems(Mutex::new(None)));

            let flusher = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                let _ = lock(&flusher.state::<AppState>()).flush();
            });

            let watcher = app.handle().clone();
            std::thread::spawn(move || watch_folder(&watcher));

            let host = app.handle().clone();
            std::thread::spawn(move || ai::serve(host));

            let new_item = MenuItem::with_id(app, "new", "新しい付箋", true, None::<&str>)?;
            let board_item = MenuItem::with_id(app, "board", "新しいボード", true, None::<&str>)?;
            let toggle_item = MenuItem::with_id(app, "toggle", "すべて表示／隠す", true, None::<&str>)?;
            let settings_item = MenuItem::with_id(app, "settings", "設定…", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "終了", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&new_item, &board_item, &toggle_item, &settings_item, &quit_item])?;
            *app.state::<TrayItems>().0.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((new_item.clone(), toggle_item.clone()));
            let mut tray = TrayIconBuilder::with_id("main").menu(&menu).tooltip("Fusenmark（クリックですべて出す・右クリックでメニュー）");
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            // 左クリックで全部出す、右クリックでメニュー。窓を作る操作は別の糸から頼む（同じ流れで作ると固まることがあるため）
            tray.show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle().clone();
                        std::thread::spawn(move || show_all(&app));
                    }
                })
                .on_menu_event(|app, event| {
                    let (app, id) = (app.clone(), event.id.as_ref().to_string());
                    if id == "quit" {
                        quit(&app);
                        return;
                    }
                    std::thread::spawn(move || match id.as_str() {
                        "new" => create_note_or_explain(&app),
                        "board" => {
                            if let Err(e) = create_board(&app) {
                                eprintln!("ボードを作れませんでした: {e}");
                            }
                        }
                        "toggle" => toggle_all(&app),
                        "settings" => {
                            if let Err(e) = open_settings(&app) {
                                eprintln!("設定を開けませんでした: {e}");
                            }
                        }
                        _ => {}
                    });
                })
            .build(app)?;

            // ほかのアプリが同じキーを使っているときは登録できないが、アプリは動かす
            register_keys(app.handle(), &st);

            let handle = app.handle().clone();
            if empty {
                create_note_or_explain(&handle);
            } else {
                show_all(&handle);
            }
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            load_note,
            save_note,
            close_gone,
            save_image,
            load_image,
            set_title,
            set_color,
            set_on_top,
            set_opacity,
            set_font_size,
            shortcut_key,
            new_note,
            delete_note,
            new_board,
            load_board,
            set_board_title,
            set_board_color,
            set_board_on_top,
            set_board_folded,
            new_note_on_board,
            close_board,
            delete_board,
            open_link,
            show_settings,
            get_settings,
            save_settings,
            set_autostart,
            pick_notes_dir,
            move_notes,
            open_notes_dir,
            list_trash,
            restore_trash,
            empty_trash
        ])
        .build(tauri::generate_context!())
        .expect("起動に失敗しました");

    app.run(|app, event| match event {
        // 付箋を全部閉じてもトレイに残る（終了はトレイの「終了」から）
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() && !QUITTING.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            let _ = lock(&app.state::<AppState>()).flush();
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 開いてよい_url() {
        assert_eq!(checked_url(" https://example.com/a?b=1 "), Some("https://example.com/a?b=1"));
        assert_eq!(checked_url("mailto:a@example.com"), Some("mailto:a@example.com"));
        for bad in ["https://a.com/\"x", "https://a.com/\\x", "http://", "https://a.com/<b>"] {
            assert_eq!(checked_url(bad), None, "{bad}");
        }
        assert_eq!(checked_url("javascript:alert(1)"), None);
        assert_eq!(checked_url("file:///C:/Windows"), None);
        assert_eq!(checked_url("https://a.com/\nx"), None);
        assert_eq!(checked_url("https://a.com/\r\nevil"), None);
        assert_eq!(checked_url("https://a.com/ x"), None);
        assert_eq!(checked_url("https://"), None);
        assert_eq!(checked_url("mailto:"), None);
        assert_eq!(checked_url(&format!("https://a.com/{}", "a".repeat(3000))), None);
    }

    #[test]
    fn ショートカットは_500ms_以内の連打を受け付けない() {
        let last = AtomicU64::new(0);
        assert!(accept_shortcut(10_000, &last));
        assert!(!accept_shortcut(10_100, &last));
        assert!(!accept_shortcut(10_499, &last));
        assert!(accept_shortcut(10_500, &last));
    }

    #[test]
    fn アプリの画面の_url_だけ() {
        let ok = |u: &str| is_app_url(&tauri::Url::parse(u).unwrap());
        assert!(ok("tauri://localhost/index.html"));
        assert!(ok("http://tauri.localhost/index.html"));
        assert!(!ok("http://tauri.localhost:12345/"));
        assert!(!ok("ftp://tauri.localhost/"));
        assert!(!ok("https://example.com/"));
    }

    #[test]
    fn まだないフォルダも比べられる() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(canon_lenient(&dir.path().join("trash")), real.join("trash"));
        assert!(canon_lenient(&dir.path().join("trash").join("a")).starts_with(canon_lenient(&dir.path().join("trash"))));
    }
}
