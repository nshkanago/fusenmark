//! ボード（台紙）の窓の動き。Windows の窓の通知を直接受ける。
//! - 貼った付箋は、ボードを「持ち主」にする（付箋がいつもボードの上に出て、前に出るときも一緒に出る）。
//! - ボードが動いたら、その通知の中で貼った付箋も同じだけ動かす（遅れて見えないように）。
//! - 付箋を動かし終えたら知らせる（ボードの上に落としたかを調べるため）。
//!
//! 持ち主の窓が壊れると貼った付箋の窓も壊れるので、ボードの窓を閉じる前に必ず `set_owner(付箋, None)` で外す。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, EnumThreadWindows, GW_OWNER, GWLP_HWNDPARENT, GetWindow,
    GetWindowRect, IsIconic, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
    WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_SIZING, WM_WINDOWPOSCHANGED,
};

const SUBCLASS_ID: usize = 0x6d64_6675;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Note = 1,
    Board = 2,
}

/// 付箋を動かし終えたときに呼ぶ（窓の通知の中なので、すぐ返ること）
static ON_DROP: OnceLock<fn(isize)> = OnceLock::new();

pub fn on_drop(f: fn(isize)) {
    let _ = ON_DROP.set(f);
}

#[derive(Clone, Copy, Default)]
struct Track {
    /// 最後に見た場所
    last: Rect,
    /// つかんで動かし始めた場所（動かしていなければ None）
    start: Option<Rect>,
    /// つかんで大きさを変えている
    sizing: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn center(&self) -> (i32, i32) {
        (self.left + (self.right - self.left) / 2, self.top + (self.bottom - self.top) / 2)
    }
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    fn size(&self) -> (i32, i32) {
        (self.right - self.left, self.bottom - self.top)
    }
}

/// ボードが動いたぶん（動いていない・大きさを変えただけなら None）
fn board_shift(old: Rect, new: Rect, dragging: bool, sizing: bool) -> Option<(i32, i32)> {
    // つかんで動かしている間は、画面の倍率が変わって大きさが変わっても付いていく。
    // それ以外（Win＋矢印など）は、大きさが変わらないときだけ付いていく
    let moving = if dragging { !sizing } else { old.size() == new.size() };
    let d = (new.left - old.left, new.top - old.top);
    (moving && d != (0, 0)).then_some(d)
}

thread_local! {
    static TRACKS: RefCell<HashMap<isize, Track>> = RefCell::new(HashMap::new());
}

/// TRACKS を借りたまま窓を動かすと、その通知でここへ戻ってきて落ちるので、読み書きはこの中だけで済ませる
fn with_track<R>(key: isize, f: impl FnOnce(&mut Track) -> R) -> R {
    TRACKS.with(|t| f(t.borrow_mut().entry(key).or_default()))
}

pub fn rect(hwnd: isize) -> Option<Rect> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: r は有効な書き込み先。無効な hwnd なら 0 が返る
    (unsafe { GetWindowRect(hwnd as HWND, &mut r) } != 0)
        .then_some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

/// 窓の通知を受け始める。窓を作った糸（メインの糸）から呼ぶ
pub fn install(hwnd: isize, kind: Kind) {
    let last = rect(hwnd).unwrap_or_default();
    TRACKS.with(|t| t.borrow_mut().insert(hwnd, Track { last, ..Default::default() }));
    // SAFETY: proc は 'static な関数。窓が壊れるとき（WM_NCDESTROY）に外す
    unsafe { SetWindowSubclass(hwnd as HWND, Some(proc), SUBCLASS_ID, kind as usize) };
}

/// 付箋の持ち主をボードにする（None で外す）
pub fn set_owner(note: isize, board: Option<isize>) {
    // SAFETY: 同じアプリの窓の持ち主を変えるだけ。無効な hwnd なら失敗して何も起きない
    unsafe { SetWindowLongPtrW(note as HWND, GWLP_HWNDPARENT, board.unwrap_or(0)) };
}

struct Find {
    board: HWND,
    found: Vec<HWND>,
}

unsafe extern "system" fn find_notes(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: lparam は notes_of の中の Find を指す（EnumThreadWindows の間だけ使う）
    let f = unsafe { &mut *(lparam as *mut Find) };
    let mut data = 0usize;
    // 入力の窓や吹き出しも持ち主がボードになるので、付箋の窓だけを選ぶ
    let ours = unsafe {
        GetWindow(hwnd, GW_OWNER) == f.board && GetWindowSubclass(hwnd, Some(proc), SUBCLASS_ID, &mut data) != 0
    };
    if ours && data == Kind::Note as usize {
        f.found.push(hwnd);
    }
    1
}

fn notes_of(board: HWND) -> Vec<HWND> {
    let mut f = Find { board, found: Vec::new() };
    // SAFETY: f は呼び出しの間ずっと生きている
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(find_notes), &mut f as *mut Find as LPARAM) };
    f.found
}

/// 貼ってある付箋を、まとめて（同じ描画で）ずらす
fn move_notes(board: HWND, (dx, dy): (i32, i32)) {
    let notes = notes_of(board);
    if notes.is_empty() {
        return;
    }
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    // SAFETY: 自分のアプリの窓を動かすだけ。途中で失敗すると null が返るので、そこでやめる
    unsafe {
        let mut h: *mut c_void = BeginDeferWindowPos(notes.len() as i32);
        for n in notes {
            if h.is_null() {
                return;
            }
            let Some(r) = rect(n as isize) else { continue };
            h = DeferWindowPos(h, n, std::ptr::null_mut(), r.left + dx, r.top + dy, 0, 0, flags);
        }
        if !h.is_null() {
            EndDeferWindowPos(h);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, kind: usize) -> LRESULT {
    let key = hwnd as isize;
    match msg {
        WM_ENTERSIZEMOVE => {
            let r = rect(key);
            with_track(key, |t| {
                t.start = r;
                t.sizing = false;
            });
        }
        WM_SIZING => with_track(key, |t| t.sizing = true),
        WM_EXITSIZEMOVE => {
            let r = rect(key);
            let moved = with_track(key, |t| {
                let start = t.start.take();
                !t.sizing && start.zip(r).is_some_and(|(a, b)| (a.left, a.top) != (b.left, b.top))
            });
            if moved && kind == Kind::Note as usize {
                if let Some(f) = ON_DROP.get() {
                    f(key);
                }
            }
        }
        WM_WINDOWPOSCHANGED if kind == Kind::Board as usize => {
            // SAFETY: 受けた通知をそのまま次へ渡す
            let res = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            // 最小化すると画面の外の場所が来るので、無視する
            if unsafe { IsIconic(hwnd) } == 0 {
                if let Some(new) = rect(key) {
                    let shift = with_track(key, |t| {
                        let old = std::mem::replace(&mut t.last, new);
                        board_shift(old, new, t.start.is_some(), t.sizing)
                    });
                    if let Some(d) = shift {
                        move_notes(hwnd, d);
                    }
                }
            }
            return res;
        }
        WM_NCDESTROY => {
            TRACKS.with(|t| t.borrow_mut().remove(&key));
            // SAFETY: 自分が付けたものを外す
            unsafe { RemoveWindowSubclass(hwnd, Some(proc), SUBCLASS_ID) };
        }
        _ => {}
    }
    // SAFETY: 受けた通知をそのまま次へ渡す
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, w: i32, h: i32) -> Rect {
        Rect { left, top, right: left + w, bottom: top + h }
    }

    #[test]
    fn ボードが動いたぶんだけ付いていく() {
        let a = r(100, 100, 600, 400);
        assert_eq!(board_shift(a, r(130, 90, 600, 400), true, false), Some((30, -10)));
        assert_eq!(board_shift(a, r(130, 90, 600, 400), false, false), Some((30, -10)));
        assert_eq!(board_shift(a, a, true, false), None);
        // 左の端をつかんで大きさを変えたとき、Win＋矢印で画面の半分にしたときは、付箋は動かない
        assert_eq!(board_shift(a, r(80, 100, 620, 400), true, true), None);
        assert_eq!(board_shift(a, r(0, 0, 960, 1040), false, false), None);
        // 倍率の違う画面へ動かしたときは、大きさが変わっても付いていく
        assert_eq!(board_shift(a, r(1950, 100, 750, 500), true, false), Some((1850, 0)));
    }

    #[test]
    fn 付箋の真ん中がボードの中にあるか() {
        let b = r(0, 0, 600, 400);
        assert!(b.contains(r(-100, 10, 300, 300).center()));
        assert!(!b.contains(r(-200, 10, 300, 300).center()));
        assert!(b.contains((0, 0)));
        assert!(!b.contains((600, 0)));
    }
}
