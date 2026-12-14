// ボード（付箋を貼る台紙）の画面。付箋そのものは別の窓で、この上に重なる
const { invoke } = window.__TAURI__.core;
const win = window.__TAURI__.window.getCurrentWindow();
const $ = (id) => document.getElementById(id);

let title = "";
let onTop = false;
let folded = false;

function fail(label) {
  return (e) => {
    console.error(e);
    $("status").textContent = `${label}：${e}`;
    $("status").hidden = false;
  };
}
const ok = () => {
  $("status").hidden = true;
};

function applyTitle() {
  $("title").textContent = title || "ボードの名前";
  $("title").classList.toggle("empty", !title);
  $("title").title = `${title ? `${title}\n` : ""}クリックか F2 で名前を書く。ドラッグで、貼ってある付箋ごと動かす`;
}
function applyColor(color) {
  document.body.className = `color-${color}`;
  for (const b of document.querySelectorAll(".swatch")) b.classList.toggle("current", b.dataset.color === color);
}
function applyOnTop(v) {
  onTop = v;
  $("btn-top").classList.toggle("on", v);
  $("btn-top").title = v ? "最前面の固定をやめる" : "最前面に固定（貼ってある付箋も）";
}
function applyFolded(v) {
  folded = v;
  $("btn-fold").textContent = v ? "▸" : "▾";
  $("btn-fold").title = v ? "広げる（貼ってある付箋も出す）" : "たたむ（貼ってある付箋も隠す）";
  // たたむとバーしか見えないので、バーの下に出るものは閉じる
  if (v) $("look-panel").hidden = true;
  $("btn-look").hidden = v;
  $("btn-new").hidden = v;
  document.querySelector("main").hidden = v;
}

// --- 名前：クリック・F2 で書く。Enter・外を押すと決まる、Esc でやめる
function editTitle() {
  const input = $("title-input");
  if (!input.hidden) return;
  input.value = title;
  $("title").hidden = true;
  input.hidden = false;
  input.focus();
  input.select();
}
async function endTitle(save) {
  const input = $("title-input");
  if (input.hidden) return;
  input.hidden = true;
  $("title").hidden = false;
  if (!save || input.value.trim() === title) return;
  try {
    title = await invoke("set_board_title", { title: input.value });
    ok();
  } catch (e) {
    fail("名前を変えられませんでした")(e);
  }
  applyTitle();
}
let from = null;
let dragged = false;
$("title").addEventListener("mousedown", (e) => {
  if (e.button !== 0) return;
  from = [e.clientX, e.clientY];
  dragged = false;
});
$("title").addEventListener("mousemove", (e) => {
  if (!from || !(e.buttons & 1) || Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 4) return;
  from = null;
  dragged = true;
  win.startDragging().catch(() => {});
});
$("title").addEventListener("click", () => {
  from = null;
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
  if (e.key === "Enter" || e.key === "Escape") {
    e.preventDefault();
    endTitle(e.key === "Enter");
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "F2") {
    e.preventDefault();
    editTitle();
  }
});

$("btn-new").addEventListener("click", () => invoke("new_note_on_board").then(ok, fail("新しい付箋を作れませんでした")));
$("btn-fold").addEventListener("click", async () => {
  try {
    await invoke("set_board_folded", { folded: !folded });
    applyFolded(!folded);
    ok();
  } catch (e) {
    fail("たたむ・広げるができませんでした")(e);
  }
});
$("btn-top").addEventListener("click", async () => {
  try {
    await invoke("set_board_on_top", { onTop: !onTop });
    applyOnTop(!onTop);
    ok();
  } catch (e) {
    fail("最前面を切り替えられませんでした")(e);
  }
});
$("btn-close").addEventListener("click", async () => {
  await endTitle(true);
  invoke("close_board").catch(fail("閉じられませんでした"));
});
$("btn-look").addEventListener("click", () => {
  $("look-panel").hidden = !$("look-panel").hidden;
});
document.addEventListener("mousedown", (e) => {
  if (!e.target.closest("#look-panel, #btn-look")) $("look-panel").hidden = true;
});
$("colors").addEventListener("click", async (e) => {
  const color = e.target.dataset?.color;
  if (!color) return;
  try {
    await invoke("set_board_color", { color });
    applyColor(color);
    ok();
  } catch (err) {
    fail("色を変えられませんでした")(err);
  }
});

// 消すのは2回押し（付箋は残る）
let armed = null;
function disarm() {
  clearTimeout(armed);
  armed = null;
  $("btn-delete").classList.remove("armed");
  $("btn-delete").textContent = "🗑";
}
$("btn-delete").addEventListener("click", () => {
  if (!armed) {
    $("btn-delete").classList.add("armed");
    $("btn-delete").textContent = "もう一度でボードだけ消す";
    armed = setTimeout(disarm, 3000);
    return;
  }
  disarm();
  invoke("delete_board").catch(fail("消せませんでした"));
});

invoke("load_board")
  .then((meta) => {
    title = meta.title;
    applyColor(meta.color);
    applyOnTop(meta.on_top);
    applyFolded(meta.folded);
    applyTitle();
  })
  .catch(fail("読み込めませんでした"))
  .finally(() => document.documentElement.classList.remove("loading"));
