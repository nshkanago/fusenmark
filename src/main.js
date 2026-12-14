import { render, toggleTask, normalize, isAllowedUrl, titleOf, caretFor, outdent } from "./markdown.js";

// Tauri の外（ブラウザでの見た目確認）では localStorage を使う仮の保存先にする
const tauri = window.__TAURI__;
const backend = tauri
  ? {
      load: () => tauri.core.invoke("load_note"),
      save: (content, base, settled) => tauri.core.invoke("save_note", { content, base, settled }),
      setTitle: (title) => tauri.core.invoke("set_title", { title }),
      startDrag: () => tauri.window.getCurrentWindow().startDragging(),
      setColor: (color) => tauri.core.invoke("set_color", { color }),
      setOnTop: (onTop) => tauri.core.invoke("set_on_top", { onTop }),
      setOpacity: (opacity) => tauri.core.invoke("set_opacity", { opacity }),
      newNote: () => tauri.core.invoke("new_note"),
      remove: () => tauri.core.invoke("delete_note"),
      openLink: (url) => tauri.core.invoke("open_link", { url }),
      shortcutKey: () => tauri.core.invoke("shortcut_key"),
      setFontSize: (size) => tauri.core.invoke("set_font_size", { size }),
      showSettings: () => tauri.core.invoke("show_settings"),
      onSettings: (f) => tauri.event.listen("settings-changed", (e) => f(e.payload)),
      onBoard: (f) => tauri.webviewWindow.getCurrentWebviewWindow().listen("board-changed", (e) => f(e.payload)),
      newBoard: () => tauri.core.invoke("new_board"),
      onFile: (f) => tauri.webviewWindow.getCurrentWebviewWindow().listen("file-changed", () => f()),
      onGone: (f) => tauri.webviewWindow.getCurrentWebviewWindow().listen("file-gone", () => f()),
      saveImage: (bytes) => tauri.core.invoke("save_image", bytes),
      loadImage: (name) => tauri.core.invoke("load_image", { name }),
      closeGone: () => tauri.core.invoke("close_gone"),
      onDirChanged: (f) => tauri.event.listen("notes-dir-changed", () => f()),
      // 閉じる前の保存は onCloseRequested が行う
      close: () => tauri.window.getCurrentWindow().close(),
    }
  : {
      load: async () => JSON.parse(localStorage.getItem("preview-note") || "null") ?? { content: "", meta: { color: "yellow", on_top: false } },
      save: async (content) => update({ content }),
      setTitle: async (title) => title,
      startDrag: async () => {},
      setColor: async (color) => update({ meta: { ...current().meta, color } }),
      setOnTop: async (on_top) => update({ meta: { ...current().meta, on_top } }),
      setOpacity: async (opacity) => update({ meta: { ...current().meta, opacity } }),
      newNote: async () => alert("（プレビュー）新しい付箋"),
      remove: async () => { localStorage.removeItem("preview-note"); location.reload(); },
      openLink: async (url) => window.open(url, "_blank", "noopener"),
      shortcutKey: async () => null,
      setFontSize: async (size) => size,
      showSettings: async () => alert("（プレビュー）設定"),
      onSettings: async () => {},
      onBoard: async () => {},
      newBoard: async () => alert("（プレビュー）新しいボード"),
      onFile: async () => {},
      onGone: async () => {},
      saveImage: async () => { throw "（プレビューでは使えません）"; },
      loadImage: async () => { throw "（プレビューでは使えません）"; },
      closeGone: async () => {},
      onDirChanged: async () => {},
      close: async () => alert("（プレビュー）閉じる"),
    };
function current() {
  return JSON.parse(localStorage.getItem("preview-note") || "null") ?? { content: "", meta: { color: "yellow", on_top: false } };
}
function update(patch) {
  localStorage.setItem("preview-note", JSON.stringify({ ...current(), ...patch }));
}

const $ = (id) => document.getElementById(id);
const view = $("view");
const editor = $("editor");
const status = $("status");

let content = "";
let noteTitle = ""; // タイトル欄の文字（空ならファイル名は本文の1行目）
let savedContent = null; // 最後に保存できた（または読み込んだ）中身。同じなら保存しない
let byAi = false; // AI が作った付箋
let loaded = false; // 読み込みに失敗した付箋は、中身を守るため書き換えない
let deleting = false;
let onTop = false;
const MIN_OPACITY = 0.3; // store.rs の MIN_OPACITY と同じ
let opacity = 1;
let opacityTimer = null;
let saveTimer = null;
let fileStale = false; // 書いている間に外でファイルが変わった（書き終えたら読み直す）
let composing = false; // かな漢字の変換の途中
let nameStale = false; // 書いている途中の保存をして、ファイル名をまだ題名に合わせていない
// 文字：設定の大きさとフォント、付箋ごとの大きさ（null は設定の大きさ）
let baseSize = 14;
let noteSize = null;
let fontTimer = null;
// settings.rs の FONTS と同じ名前。CSS のフォント名に直す
const FONTS = {
  system: '"Segoe UI", "Yu Gothic UI", "Meiryo", sans-serif',
  meiryo: '"Meiryo", "Meiryo UI", sans-serif',
  "yu-gothic": '"Yu Gothic", "Yu Gothic UI", sans-serif',
  "biz-ud": '"BIZ UDPGothic", "BIZ UDGothic", sans-serif',
  "ms-gothic": '"MS Gothic", monospace',
  consolas: '"Consolas", "BIZ UDGothic", monospace',
};
let lastCaret = null; // 前回編集をやめた位置

// 知らせ（編集中も表示中も見える場所に出す）。kind ごとに出し分け、直ったら消す
const messages = new Map();
function setStatus(kind, text) {
  if (text) messages.set(kind, text);
  else messages.delete(kind);
  status.textContent = [...messages.values()].join(" ／ ");
  status.hidden = messages.size === 0;
}
function fail(kind, label) {
  return (e) => {
    console.error(e);
    setStatus(kind, `${label}：${e}`);
  };
}

function updateTitle() {
  const title = noteTitle || titleOf(content);
  document.title = title;
  const bar = $("title");
  bar.textContent = (byAi ? "🤖 " : "") + (noteTitle || "タイトル");
  bar.classList.toggle("empty", !noteTitle);
  bar.title = `${byAi ? "🤖 AI が作った付箋\n" : ""}${noteTitle ? `${noteTitle}\n` : ""}クリックか F2 でタイトルを書く（ファイル名になる）。ドラッグで付箋を動かす`;
  tauri?.window?.getCurrentWindow().setTitle(title).catch(() => {});
}

// 保存できた（または保存の必要がなかった）ら true、失敗したら false
// settled は書き終えたか（書き終えたときだけ、ファイル名を題名に合わせる）
// 1つずつ順に保存する（重なると、自分が書いたものを外の変更と取り違えるため）
let saving = Promise.resolve(true);
function saveNow(settled = true) {
  clearTimeout(saveTimer);
  saveTimer = null;
  saving = saving.then(() => doSave(settled));
  return saving;
}

async function doSave(settled) {
  if (!loaded || deleting || (content === savedContent && !(settled && nameStale))) return true;
  updateTitle();
  const text = content;
  nameStale = !settled;
  try {
    const split = await backend.save(text, savedContent ?? "", settled);
    savedContent = text;
    if (split) {
      setStatus("split", "別の所でも書き換えられていたので、その内容を別の付箋に分けました");
      setTimeout(() => setStatus("split", null), 15000);
    }
    setStatus("save", null);
    return true;
  } catch (e) {
    fail("save", "保存できませんでした（書いた内容はまだ画面にあります）")(e);
    return false;
  }
}

function scheduleSave() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => saveNow(false), 400);
}

function renderView() {
  view.innerHTML = content.trim() ? render(content) : loaded ? '<p class="hint">ダブルクリックで書く</p>' : "";
  showImages();
}

// --- 画像：Ctrl+V か、ファイルを落として貼る。保存場所の images に置き、中身には ![画像](images/名前) と書く
const images = new Map(); // 名前 → 読み込んだ画像（描き直すたびに読まないように）
// 種類を決めて渡す（Rust の側で、中身がその種類の画像かは確かめてある）
const imageType = (name) => ({ png: "image/png", gif: "image/gif", webp: "image/webp" })[name.split(".").pop().toLowerCase()] ?? "image/jpeg";

async function showImages() {
  const shown = new Set([...view.querySelectorAll("img[data-image]")].map((i) => i.dataset.image));
  // 中身から消えた画像は、覚えておかない（メモリを返す）
  for (const [name, url] of images) {
    if (shown.has(name)) continue;
    images.delete(name);
    url.then((u) => URL.revokeObjectURL(u), () => {});
  }
  for (const img of view.querySelectorAll("img[data-image]")) {
    const name = img.dataset.image;
    try {
      if (!images.has(name)) images.set(name, backend.loadImage(name).then((b) => URL.createObjectURL(new Blob([b], { type: imageType(name) }))));
      img.src = await images.get(name);
    } catch {
      images.delete(name); // 同期であとから届くかもしれないので、次に描くときにまた読む
      const note = document.createElement("span");
      note.className = "no-image";
      note.textContent = `（画像が見つかりません：${name}）`;
      img.replaceWith(note);
    }
  }
}

// 種類が分からないファイル（関連付けのない .webp など）は拡張子で見る。中身は Rust の側で確かめる
const imageFiles = (data) =>
  [...(data?.files ?? [])].filter((f) => f.type.startsWith("image/") || /\.(png|jpe?g|gif|webp)$/i.test(f.name));

async function addImages(files) {
  if (!loaded || deleting) return;
  for (const f of files) {
    let name;
    try {
      if (f.size > 10 * 1024 * 1024) throw "画像が大きすぎます（10 MB まで）";
      name = await backend.saveImage(new Uint8Array(await f.arrayBuffer()));
    } catch (e) {
      return fail("image", "画像を貼れませんでした")(e);
    }
    if (!loaded || deleting) return; // 置いている間に消された
    const text = `![画像](images/${name})`;
    if (editor.hidden) {
      const head = content.trimEnd();
      content = head ? `${head}\n\n${text}\n` : `${text}\n`;
      renderView();
      view.parentElement.scrollTop = view.scrollTop = 1e9;
      await saveNow();
    } else {
      const empty = !editor.value.trim();
      const before = editor.value.slice(0, editor.selectionStart);
      editor.setRangeText(`${before && !before.endsWith("\n") ? "\n" : ""}${text}\n`, editor.selectionStart, editor.selectionEnd, "end");
      content = normalize(editor.value);
      scheduleSave();
      if (empty) {
        // 画像だけの付箋は、すぐ画像で見せる
        leaveEdit();
        view.focus();
      }
    }
  }
  setStatus("image", null);
}

document.addEventListener("paste", (e) => {
  // 表計算などは文字と画像を一緒に渡すので、文字があれば文字を貼る
  const files = imageFiles(e.clipboardData);
  if (!files.length || titleEditing() || e.clipboardData.getData("text/plain").trim()) return;
  e.preventDefault();
  addImages(files);
});
// 落とされたファイルを、画面がそのまま開いてしまわないようにする
document.addEventListener("dragover", (e) => {
  if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
});
document.addEventListener("drop", (e) => {
  if (!e.dataTransfer?.types.includes("Files")) return;
  e.preventDefault();
  const files = imageFiles(e.dataTransfer);
  if (files.length) addImages(files);
  else setStatus("image", "貼れるのは画像（PNG・JPEG・GIF・WebP）だけです");
});

function enterEdit(caret = lastCaret) {
  if (!editor.hidden || !loaded) return;
  editor.value = content;
  view.hidden = true;
  editor.hidden = false;
  editor.focus();
  const at = caret == null || caret > editor.value.length ? editor.value.length : caret;
  editor.setSelectionRange(at, at);
}

function leaveEdit() {
  if (editor.hidden) return;
  content = normalize(editor.value);
  lastCaret = editor.selectionStart;
  editor.hidden = true;
  view.hidden = false;
  renderView();
  saveNow().then(() => {
    if (fileStale) reloadFile();
  });
}

// --- タイトル：クリック・F2 で書く、ドラッグで付箋を動かす。Enter で決めて本文へ、Esc でやめる
let titleSaving = Promise.resolve(true);
const titleEditing = () => !$("title-input").hidden;

function editTitle() {
  if (!loaded || deleting || titleEditing()) return;
  const input = $("title-input");
  input.value = noteTitle;
  $("title").hidden = true;
  input.hidden = false;
  input.focus();
  input.select();
}

function endTitle(save) {
  if (!titleEditing()) return titleSaving;
  const next = $("title-input").value;
  $("title-input").hidden = true;
  $("title").hidden = false;
  if (save && next.trim() !== noteTitle && loaded && !deleting) titleSaving = saveTitle(next);
  return titleSaving;
}

async function saveTitle(next) {
  const before = noteTitle;
  noteTitle = next.trim();
  updateTitle();
  try {
    noteTitle = await backend.setTitle(next);
    setStatus("title", null);
    return true;
  } catch (e) {
    noteTitle = before;
    fail("title", "タイトルを変えられませんでした")(e);
    return false;
  } finally {
    updateTitle();
  }
}

let dragFrom = null;
let dragged = false;
$("title").addEventListener("mousedown", (e) => {
  if (e.button !== 0) return;
  dragFrom = [e.clientX, e.clientY];
  dragged = false;
});
$("title").addEventListener("mousemove", (e) => {
  if (!dragFrom || !(e.buttons & 1)) return;
  if (Math.hypot(e.clientX - dragFrom[0], e.clientY - dragFrom[1]) < 4) return;
  dragFrom = null;
  dragged = true;
  backend.startDrag().catch(() => {});
});
$("title").addEventListener("click", () => {
  dragFrom = null;
  if (!dragged) editTitle();
});
$("title").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    editTitle();
  }
});
$("title-input").addEventListener("blur", () => endTitle(true));
$("title-input").addEventListener("keydown", (e) => {
  if (e.isComposing) return; // 変換の確定の Enter・Esc
  if (e.key === "Enter") {
    e.preventDefault();
    endTitle(true);
    enterEdit();
  } else if (e.key === "Escape") {
    e.preventDefault();
    endTitle(false);
    view.focus();
  }
});

function applyColor(color) {
  document.body.className = `color-${color}`;
  for (const b of document.querySelectorAll(".swatch")) b.classList.toggle("current", b.dataset.color === color);
}

function applyOpacity(v) {
  const n = Number(v);
  opacity = Number.isFinite(n) ? Math.round(Math.min(1, Math.max(MIN_OPACITY, n)) * 100) / 100 : 1;
  document.documentElement.style.opacity = String(opacity);
  // 画面には透過率（0%＝透けない）で出す。保存する値は不透明度（1＝透けない）のまま
  const pct = 100 - Math.round(opacity * 100);
  $("opacity-range").value = String(pct);
  $("opacity-value").textContent = `${pct}%`;
  $("btn-look").title = `色と透過率（今の透過率 ${pct}%。付箋の上の Alt＋ホイールでも変えられる）`;
  $("btn-look").classList.toggle("on", opacity < 1);
}

async function saveOpacity() {
  clearTimeout(opacityTimer);
  opacityTimer = null;
  try {
    await backend.setOpacity(opacity);
    setStatus("opacity", null);
    return true;
  } catch (e) {
    fail("opacity", "透過率を保存できませんでした")(e);
    return false;
  }
}

// 見た目はすぐ変え、保存は動かし終わってから（0.3 秒待つ）。値が変わらなければ何もしない
function changeOpacity(v) {
  if (!loaded || deleting) return;
  const before = opacity;
  applyOpacity(v);
  if (opacity === before) return;
  clearTimeout(opacityTimer);
  opacityTimer = setTimeout(saveOpacity, 300);
}

function applyStyle(style) {
  if (style) {
    baseSize = Number(style.font_size) || 14;
    document.documentElement.style.setProperty("--note-font", FONTS[style.font] ?? FONTS.system);
  }
  const size = noteSize ?? baseSize;
  document.documentElement.style.setProperty("--note-size", `${size}px`);
}

// Ctrl＋ホイールで、この付箋の文字の大きさを変える（1目盛り 1px。8〜40px）。Ctrl+0 で設定の大きさに戻す
function changeFontSize(next) {
  if (!loaded || deleting) return;
  noteSize = next == null ? null : Math.min(40, Math.max(8, Math.round(next)));
  applyStyle();
  setStatus("font", null);
  clearTimeout(fontTimer);
  fontTimer = setTimeout(() => {
    fontTimer = null;
    backend.setFontSize(noteSize).catch(fail("font", "文字の大きさを保存できませんでした"));
  }, 300);
}

function applyOnTop(v) {
  onTop = v;
  $("btn-top").classList.toggle("on", v);
  $("btn-top").title = v ? "最前面の固定をやめる" : "最前面に固定";
}

// ボードに貼っている間は、最前面の固定はボードに任せる
function applyBoard(on) {
  $("btn-top").hidden = on;
}

// ダブルクリックした語の所から書き始める（見つからなければ前回の位置）
view.addEventListener("dblclick", (e) => {
  if (e.target.closest("a, input")) return;
  const sel = window.getSelection();
  const word = sel?.toString().trim();
  let caret = null;
  if (word && sel.rangeCount) {
    const before = document.createRange();
    before.setStart(view, 0);
    before.setEnd(sel.getRangeAt(0).startContainer, sel.getRangeAt(0).startOffset);
    const k = before.toString().split(word).length - 1;
    caret = caretFor(content, word, k);
  }
  enterEdit(caret ?? lastCaret);
});

view.addEventListener("click", (e) => {
  const box = e.target.closest('input[type="checkbox"][data-line]');
  if (box) {
    e.preventDefault();
    if (!loaded) return;
    content = toggleTask(content, Number(box.dataset.line));
    renderView();
    saveNow();
    return;
  }
  const a = e.target.closest("a[href]");
  if (a) {
    e.preventDefault();
    const url = a.getAttribute("href");
    if (isAllowedUrl(url)) backend.openLink(url).then(() => setStatus("link", null), fail("link", "リンクを開けませんでした"));
  }
});
// 中クリックなどでも付箋の中でページを開かない
view.addEventListener("auxclick", (e) => {
  if (e.target.closest("a[href]")) e.preventDefault();
});

view.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    enterEdit();
  }
});

editor.addEventListener("compositionstart", () => { composing = true; });
editor.addEventListener("compositionend", () => { composing = false; });
editor.addEventListener("input", () => {
  content = normalize(editor.value);
  scheduleSave();
});

editor.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    e.preventDefault();
    leaveEdit();
    view.focus();
  } else if (e.key === "Tab") {
    // Tab で字下げ、Shift+Tab で戻す（リストの入れ子用）
    e.preventDefault();
    if (e.shiftKey) {
      const [v, a, b] = outdent(editor.value, editor.selectionStart, editor.selectionEnd);
      editor.value = v;
      editor.setSelectionRange(a, b);
    } else {
      editor.setRangeText("  ", editor.selectionStart, editor.selectionEnd, "end");
    }
    content = normalize(editor.value);
    scheduleSave();
  }
});

// ほかのウィンドウへ切り替えただけなら編集を続ける（保存だけする）。付箋の中のほかの所を押したら表示に戻る
editor.addEventListener("blur", () => {
  setTimeout(() => {
    if (document.hasFocus()) leaveEdit();
    else saveNow();
  }, 0);
});

document.addEventListener("keydown", (e) => {
  if (e.ctrlKey && (e.key === "0" || e.key === "=" || e.key === "-" || e.key === "+" || e.key === ";")) {
    // 画面の拡大縮小は使わず、文字の大きさに回す
    e.preventDefault();
    if (e.key === "0") changeFontSize(null);
    else changeFontSize((noteSize ?? baseSize) + (e.key === "-" ? -1 : 1));
    return;
  }
  if (e.key === "F2") {
    e.preventDefault();
    editTitle();
    return;
  }
  if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "b") {
    e.preventDefault();
    backend.newBoard().then(() => setStatus("board", null), fail("board", "ボードを作れませんでした"));
    return;
  }
  if (e.ctrlKey && e.key === ",") {
    e.preventDefault();
    backend.showSettings().catch(fail("settings", "設定を開けませんでした"));
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "e") {
    e.preventDefault();
    editor.hidden ? enterEdit() : leaveEdit();
  }
});

$("btn-new").addEventListener("click", () =>
  backend.newNote().then(() => setStatus("new", null), fail("new", "新しい付箋を作れませんでした")),
);

$("btn-top").addEventListener("click", async () => {
  try {
    await backend.setOnTop(!onTop);
    applyOnTop(!onTop);
    setStatus("top", null);
  } catch (e) {
    fail("top", "最前面を切り替えられませんでした")(e);
  }
});

$("btn-look").addEventListener("click", () => {
  $("look-panel").hidden = !$("look-panel").hidden;
});
$("opacity-range").addEventListener("input", (e) => changeOpacity(1 - Number(e.target.value) / 100));
// スライダーの外を押したら閉じる
document.addEventListener("mousedown", (e) => {
  if (!e.target.closest("#look-panel, #btn-look")) $("look-panel").hidden = true;
});
// Alt＋ホイールで透過率を変える（上で下げる＝はっきり、下で上げる＝透ける。1目盛り 5%）
document.addEventListener(
  "wheel",
  (e) => {
    if (e.ctrlKey && !e.altKey) {
      // 画面の拡大ではなく、この付箋の文字の大きさを変える
      e.preventDefault();
      if (e.deltaY !== 0) changeFontSize((noteSize ?? baseSize) + (e.deltaY < 0 ? 1 : -1));
      return;
    }
    if (!e.altKey) return;
    e.preventDefault();
    if (e.deltaY === 0) return; // 横スクロールでは変えない
    changeOpacity(opacity + (e.deltaY < 0 ? 0.05 : -0.05));
  },
  { passive: false },
);

$("colors").addEventListener("click", async (e) => {
  const color = e.target.dataset?.color;
  if (!color) return;
  try {
    await backend.setColor(color);
    applyColor(color);
    setStatus("color", null);
  } catch (err) {
    fail("color", "色を変えられませんでした")(err);
  }
});

$("btn-close").addEventListener("click", () =>
  backend.close().catch(fail("close", "閉じられませんでした")),
);

// 削除は2回押し（1回目で「もう一度で削除」に変わり、3秒で元に戻る）
let deleteArmed = null;
function disarmDelete() {
  clearTimeout(deleteArmed);
  deleteArmed = null;
  const btn = $("btn-delete");
  btn.classList.remove("armed");
  btn.textContent = "🗑";
  btn.title = "この付箋を削除";
}
$("btn-delete").addEventListener("click", async () => {
  const btn = $("btn-delete");
  if (!deleteArmed) {
    btn.classList.add("armed");
    btn.textContent = "もう一度で削除";
    btn.title = "もう一度押すと削除（設定の「消した付箋」から戻せます）";
    deleteArmed = setTimeout(disarmDelete, 3000);
    return;
  }
  clearTimeout(deleteArmed);
  if (!editor.hidden) leaveEdit();
  await endTitle(true);
  await saveNow();
  clearTimeout(opacityTimer); // 消す付箋の透過率は保存しない
  deleting = true;
  try {
    await backend.remove();
  } catch (e) {
    deleting = false;
    disarmDelete();
    fail("delete", "削除できませんでした")(e);
  }
});

// 閉じる前（✕・Alt+F4・トレイの「終了」）に、書きかけの中身と透過率を保存してから閉じる。
// 保存に失敗したら閉じない（赤い帯で知らせる。トレイの「終了」のときは 5 秒で打ち切られる）
tauri?.window?.getCurrentWindow().onCloseRequested(async (event) => {
  if (!editor.hidden) content = normalize(editor.value);
  let ok = await endTitle(true);
  ok = (await saveNow()) && ok;
  if (opacityTimer && !deleting) ok = (await saveOpacity()) && ok;
  if (fontTimer && !deleting) {
    clearTimeout(fontTimer);
    fontTimer = null;
    ok = (await backend.setFontSize(noteSize).then(() => true, (e) => (fail("font", "文字の大きさを保存できませんでした")(e), false))) && ok;
  }
  if (!ok) event.preventDefault();
});

async function loadNote() {
  // 読めていた付箋は、書きかけがなければ読み直す。読み直せなくても、画面の中身はそのまま残す
  if (loaded && (titleEditing() || !editor.hidden || content !== savedContent)) return;
  try {
    const data = await backend.load();
    if (loaded && (titleEditing() || !editor.hidden || content !== savedContent)) return; // 待っている間に書き始めた
    content = normalize(data.content);
    savedContent = content;
    noteTitle = data.meta.title ?? "";
    byAi = !!data.meta.ai;
    loaded = true;
    setStatus("load", null);
    applyColor(data.meta.color);
    applyOnTop(!!data.meta.on_top);
    applyBoard(!!data.on_board);
    applyOpacity(data.meta.opacity ?? 1);
    noteSize = data.meta.font_size ?? null;
    applyStyle(data.style);
    renderView();
    updateTitle();
  } catch (e) {
    if (!loaded) fail("load", "読み込めませんでした。中身を守るため、この付箋は書き換えません")(e);
  }
}
// 書きかけがないか（あれば、外で変わった中身で画面を書き換えない。次に保存するときに別の付箋へ分かれる）
const clean = () =>
  !deleting && !composing && !titleEditing() && content === savedContent && (editor.hidden || normalize(editor.value) === savedContent);

// 外（別の端末・ほかのアプリ）でファイルが変わった：書きかけがなければ読み直す
async function reloadFile() {
  if (!loaded) return loadNote();
  fileStale = !clean();
  if (fileStale) return;
  let data;
  try {
    data = await backend.load();
  } catch {
    return; // 同期の途中かもしれないので、画面はそのまま
  }
  if (!clean()) {
    fileStale = true; // 待っている間に書き始めた
    return;
  }
  noteTitle = data.meta.title ?? "";
  applyColor(data.meta.color);
  const next = normalize(data.content);
  if (next !== content) {
    content = next;
    savedContent = next;
    if (!editor.hidden) {
      const at = Math.min(editor.selectionStart, next.length);
      editor.value = next;
      editor.setSelectionRange(at, at);
    }
    renderView();
  }
  setStatus("gone", null);
  updateTitle();
}

// 外でファイルが消えた：書いていなければ閉じる
function fileGone() {
  if (!loaded || (clean() && editor.hidden)) backend.closeGone().catch(() => {});
  else setStatus("gone", "この付箋は、別の所で消されました。続きを書くと、また保存されます");
}

// 読めなかった付箋は、ファイルが戻っているかもしれないので、押されたときと保存場所が変わったときに読み直す
window.addEventListener("focus", () => {
  if (!loaded && !deleting) loadNote();
});

function showKey() {
  backend.shortcutKey().then((key) => {
    $("btn-new").title = key ? `新しい付箋（どこでも ${key}）` : "新しい付箋";
  }, () => {});
}

(async () => {
  await loadNote();
  // 色と透過率が決まってから見せる（黒や透けた付箋が一瞬黄色く見えないように）
  document.documentElement.classList.remove("loading");
  showKey();
  // 設定画面でフォント・文字の大きさ・キーが変わったら映す
  backend.onSettings((style) => {
    applyStyle(style);
    showKey();
  });
  backend.onDirChanged(loadNote);
  backend.onBoard(applyBoard);
  backend.onFile(reloadFile);
  backend.onGone(fileGone);
  renderView();
  updateTitle();
  if (loaded && !content.trim()) enterEdit();
})();
