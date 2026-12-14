//! 保存場所のフォルダを見張り、外（別の端末との同期・ほかのアプリ）での変更を見つける。
//! Google ドライブのような仮想のドライブでも働くように、一定の時間ごとに一覧を見比べる。
//! ここでは何が起きたかを返すだけで、付箋を開く・閉じるのは呼んだ側が行う。

use crate::store::{normalize, valid_file_name};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// 一度に付箋として開く .md の上限（多すぎると動かなくなるため。超えたら1枚も開かない）
pub const MAX_ADOPT: usize = 50;
/// フォルダの .md から付箋にするのは、付箋の総数がこれを超えない間だけ
pub const MAX_TOTAL: usize = 300;
/// 続けてこの回数見つからなければ、ファイルが消えたとみなす（同期の途中で一瞬消えることがあるため）
const LOST: u32 = 2;

type Sig = (Option<SystemTime>, u64);

#[derive(Debug, PartialEq)]
pub enum Act {
    /// 見つからなかったフォルダが、また見つかった
    Back,
    /// 付箋のファイルの中身が変わった（自分で書いたときも出る）
    Changed(String),
    /// 付箋のファイルが消えた
    Gone(String),
    /// 消えていた付箋のファイルが戻った
    Return(String),
    /// 付箋のファイルの名前が外で変わった
    Relink(String, String),
    /// 新しい .md がある
    Adopt(String),
}

#[derive(Default)]
pub struct Watch {
    dir: PathBuf,
    /// フォルダが見つからない
    lost: bool,
    /// 付箋の id → 最後に見たファイルの様子と中身（空なら None）
    files: HashMap<String, (Sig, Option<u64>)>,
    /// 付箋の id → 続けて見つからなかった回数
    missing: HashMap<String, u32>,
    /// まだ付箋にしていない .md（書き終わるのを1回待つ）
    fresh: HashMap<String, Sig>,
    /// 消えたと知らせた付箋
    gone: HashSet<String>,
    /// 上限を超えて開かなかった .md の数
    pub too_many: usize,
}

/// 付箋として開いてよい .md の名前か（GitHub のフォルダにある README は開かない）
pub fn adoptable(name: &str) -> bool {
    valid_file_name(name) && !name.eq_ignore_ascii_case("README.md")
}

fn hash_file(path: &Path) -> Option<Option<u64>> {
    if fs::metadata(path).ok()?.len() > crate::store::MAX_MD {
        return None;
    }
    let text = normalize(&String::from_utf8(fs::read(path).ok()?).ok()?);
    if text.trim().is_empty() {
        return Some(None);
    }
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    Some(Some(h.finish()))
}

impl Watch {
    /// notes は付箋の（id, ファイル名）。adopt は、フォルダの .md を付箋として開く設定か
    pub fn tick(&mut self, dir: &Path, notes: &[(String, String)], adopt: bool) -> Vec<Act> {
        if self.dir != dir {
            *self = Watch { dir: dir.to_path_buf(), ..Default::default() };
        }
        let mut acts = Vec::new();
        let Ok(entries) = fs::read_dir(dir) else {
            self.lost = true;
            self.fresh.clear();
            return acts;
        };
        if std::mem::take(&mut self.lost) {
            acts.push(Act::Back);
        }
        let mut found: HashMap<String, (String, Sig)> = HashMap::new();
        for e in entries {
            // 一覧を最後まで読めなければ、消えたと間違えないように何もしない
            let Ok(e) = e else { return acts };
            let Ok(name) = e.file_name().into_string() else { continue };
            // リンク（シンボリックリンク・ジャンクション）は、たどった先が保存場所の外かもしれないので見ない
            if e.file_type().map_or(true, |t| t.is_symlink()) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if m.is_file() && m.len() <= crate::store::MAX_MD && valid_file_name(&name) {
                found.insert(name.to_lowercase(), (name, (m.modified().ok(), m.len())));
            }
        }

        for (id, file) in notes {
            let Some((name, sig)) = found.remove(&file.to_lowercase()) else {
                let n = self.missing.entry(id.clone()).or_default();
                *n = (*n + 1).min(LOST);
                continue;
            };
            self.missing.remove(id);
            let prev = self.files.get(id).copied();
            let changed = match prev {
                Some((s, _)) if s == sig => false,
                _ => match hash_file(&dir.join(&name)) {
                    Some(h) => {
                        self.files.insert(id.clone(), (sig, h));
                        prev.is_some_and(|p| p.1 != h)
                    }
                    None => false, // 読めなければ、次にまた見る
                },
            };
            if self.gone.remove(id) {
                acts.push(Act::Return(id.clone()));
            } else if changed {
                acts.push(Act::Changed(id.clone()));
            }
        }
        if !adopt {
            self.fresh.clear();
            self.too_many = 0;
            return acts;
        }

        // 付箋にしていない .md（前に見たときから変わっていないものだけ）
        let mut ready: Vec<(String, Sig)> = Vec::new();
        let mut fresh = HashMap::new();
        for (name, sig) in found.into_values().filter(|(n, _)| adoptable(n)) {
            if self.fresh.get(&name) == Some(&sig) {
                ready.push((name.clone(), sig));
            }
            fresh.insert(name, sig);
        }
        self.fresh = fresh;
        ready.sort_by(|a, b| a.0.cmp(&b.0));
        // 一度に開く数だけでなく、付箋の総数にも上限を置く（少しずつ届き続けても、窓が増え続けないように）
        self.too_many = if ready.len() > MAX_ADOPT || notes.len() + ready.len() > MAX_TOTAL { ready.len() } else { 0 };
        if self.too_many > 0 {
            return acts;
        }

        // 消えた付箋と中身が同じなら、名前が変わっただけとみなす
        let mut lost: Vec<&String> =
            notes.iter().map(|(id, _)| id).filter(|id| self.missing.get(*id).is_some_and(|n| *n >= LOST)).collect();
        let mut rest = Vec::new();
        let mut relink: Vec<(String, String, Sig, Option<u64>)> = Vec::new();
        for (name, sig) in ready {
            let Some(h) = hash_file(&dir.join(&name)) else { continue };
            let same = h.and_then(|h| lost.iter().position(|id| self.files.get(*id).is_some_and(|f| f.1 == Some(h))));
            match same {
                Some(i) => relink.push((lost.remove(i).clone(), name, sig, h)),
                None => rest.push((name, sig, h)),
            }
        }
        // 1枚消えて1枚増えただけなら、名前と中身が一緒に変わったとみなす（1行目を直すと両方変わるため）
        let just: Vec<String> = lost.iter().filter(|id| !self.gone.contains(**id)).map(|id| id.to_string()).collect();
        if just.len() == 1 && rest.len() == 1 {
            let (name, sig, h) = rest.remove(0);
            lost.retain(|id| **id != just[0]);
            relink.push((just[0].clone(), name, sig, h));
        }
        for id in lost {
            if self.gone.insert(id.clone()) {
                acts.push(Act::Gone(id.clone()));
            }
        }
        for (id, name, sig, h) in relink {
            self.files.insert(id.clone(), (sig, h));
            self.missing.remove(&id);
            self.gone.remove(&id);
            self.fresh.remove(&name);
            acts.push(Act::Relink(id, name));
        }
        for (name, _, _) in rest {
            self.fresh.remove(&name);
            acts.push(Act::Adopt(name));
        }
        acts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T {
        dir: tempfile::TempDir,
        w: Watch,
        notes: Vec<(String, String)>,
    }
    impl T {
        fn new(files: &[&str]) -> T {
            let mut t = T { dir: tempfile::tempdir().unwrap(), w: Watch::default(), notes: Vec::new() };
            for f in files {
                t.put(f, &format!("{f} の中身"));
                t.notes.push((f.trim_end_matches(".md").into(), f.to_string()));
            }
            assert_eq!(t.tick(), []);
            t
        }
        fn put(&self, f: &str, text: &str) {
            fs::write(self.dir.path().join(f), text).unwrap();
        }
        fn del(&self, f: &str) {
            fs::remove_file(self.dir.path().join(f)).unwrap();
        }
        fn tick(&mut self) -> Vec<Act> {
            self.w.tick(self.dir.path(), &self.notes, true)
        }
    }

    #[test]
    fn 新しい_md_は落ち着いてから付箋にする() {
        let mut t = T::new(&["a.md"]);
        t.put("b.md", "途中");
        t.put("README.md", "x");
        t.put("b.md.tmp", "x");
        assert_eq!(t.tick(), []);
        t.put("b.md", "途中から書き足した");
        assert_eq!(t.tick(), []);
        assert_eq!(t.tick(), [Act::Adopt("b.md".into())]);
        // 設定がオフなら開かない
        let d = t.dir.path().to_path_buf();
        for _ in 0..3 {
            assert_eq!(t.w.tick(&d, &t.notes, false), []);
        }
    }

    #[test]
    fn 外で中身が変わったら知らせる() {
        let mut t = T::new(&["a.md"]);
        t.put("a.md", "外で書き直した");
        assert_eq!(t.tick(), [Act::Changed("a".into())]);
        assert_eq!(t.tick(), []);
        // 改行の種類が変わっただけなら知らせない
        t.put("a.md", "1\n2");
        t.tick();
        t.put("a.md", "1\r\n2");
        assert_eq!(t.tick(), []);
    }

    #[test]
    fn 消えて_戻る() {
        let mut t = T::new(&["a.md"]);
        t.del("a.md");
        assert_eq!(t.tick(), []);
        assert_eq!(t.tick(), [Act::Gone("a".into())]);
        assert_eq!(t.tick(), []);
        t.put("a.md", "戻った");
        assert_eq!(t.tick(), [Act::Return("a".into())]);
    }

    #[test]
    fn 外で名前が変わったら_同じ付箋のまま() {
        // 中身が同じ（ほかにも新しい md があっても見分ける）
        let mut t = T::new(&["a.md", "b.md"]);
        t.del("a.md");
        t.put("新しい名前.md", "a.md の中身");
        t.put("別.md", "別");
        assert_eq!(t.tick(), []);
        assert_eq!(t.tick(), [Act::Relink("a".into(), "新しい名前.md".into()), Act::Adopt("別.md".into())]);
        // 名前と中身が一緒に変わった（1枚消えて1枚増えた）
        let mut t = T::new(&["a.md", "b.md"]);
        t.del("b.md");
        t.put("c.md", "まるで違う");
        t.tick();
        assert_eq!(t.tick(), [Act::Relink("b".into(), "c.md".into())]);
    }

    #[test]
    fn フォルダが見つからない間は_消えたことにしない() {
        let mut t = T::new(&["a.md"]);
        let none = t.dir.path().join("none");
        for _ in 0..4 {
            assert_eq!(t.w.tick(&none, &t.notes, true), []);
        }
        fs::create_dir(&none).unwrap();
        fs::write(none.join("a.md"), "x").unwrap();
        assert_eq!(t.w.tick(&none, &t.notes, true), [Act::Back]);
    }

    #[test]
    fn 多すぎるときは開かない() {
        let mut t = T::new(&[]);
        for i in 0..=MAX_ADOPT {
            t.put(&format!("{i}.md"), "x");
        }
        t.tick();
        assert_eq!(t.tick(), []);
        assert_eq!(t.w.too_many, MAX_ADOPT + 1);
    }
}
