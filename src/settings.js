// 設定のウィンドウ。値は Rust 側（settings.rs）でも確かめ直す
const tauri = window.__TAURI__;
const call = (cmd, args) => (tauri ? tauri.core.invoke(cmd, args) : preview(cmd, args));

const $ = (id) => document.getElementById(id);
let view = null; // Rust から受け取った今の設定
let saveTimer = null;

function show(kind, text) {
  const s = $("status");
  s.textContent = text;
  s.className = `status ${kind}`;
  s.hidden = !text;
  if (kind === "ok") setTimeout(() => { if (s.textContent === text) s.hidden = true; }, 2000);
}
const fail = (label) => (e) => show("error", `${label}：${e}`);

function fill(v) {
  view = v;
  const st = v.settings;
  for (const r of document.querySelectorAll('input[name="color"]')) r.checked = r.value === st.color;
  $("opacity").value = String(100 - Math.round(st.opacity * 100));
  $("opacity-value").textContent = `${100 - Math.round(st.opacity * 100)}%`;
  $("width").value = String(st.width);
  $("height").value = String(st.height);
  $("position").value = st.position;
  $("on_top").checked = st.on_top;
  $("font").value = st.font;
  $("font_size").value = String(st.font_size);
  $("font_size-value").textContent = `${st.font_size}px`;
  for (const id of ["key_new", "key_toggle"]) {
    // キーを押すのを待っている欄は、案内の文字を消さない
    if ($(id).classList.contains("listening")) $(id).dataset.before = st[id];
    else $(id).value = st[id];
  }
  $("key_new-state").textContent = v.key_new_ok ? "" : "ほかのアプリが使用中です。別のキーにしてください";
  $("key_toggle-state").textContent = v.key_toggle_ok ? "" : "ほかのアプリが使用中です。別のキーにしてください";
  $("taskbar").checked = st.taskbar;
  $("autostart").checked = v.autostart;
  $("ai").value = st.ai;
  $("ai_auto").checked = st.ai_auto;
  $("ai-more").hidden = st.ai === "off";
  $("ai-risk").hidden = !(st.ai === "all" && st.adopt);
  $("mcp_command").textContent = v.mcp_command;
  $("adopt").checked = st.adopt;
  $("too-many").hidden = !v.too_many;
  $("too-many").textContent = `.md が ${v.too_many} 枚届いていますが、一度に開けるのは ${v.adopt_max} 枚までなので、開いていません。`;
  $("notes_dir").textContent = v.notes_dir;
  $("btn-default").hidden = v.is_default_dir;
  $("dir-missing").hidden = !v.dir_missing;
  $("btn-open").disabled = v.dir_missing;
}

// 欄のキー（押されるのを待っている間は、待つ前のキー）
const keyOf = (id) => ($(id).classList.contains("listening") ? $(id).dataset.before : $(id).value);

function collect() {
  const color = document.querySelector('input[name="color"]:checked')?.value ?? view.settings.color;
  return {
    ...view.settings,
    color,
    opacity: (100 - Number($("opacity").value)) / 100,
    width: Number($("width").value) || view.settings.width,
    height: Number($("height").value) || view.settings.height,
    position: $("position").value,
    on_top: $("on_top").checked,
    font: $("font").value,
    font_size: Number($("font_size").value),
    key_new: keyOf("key_new"),
    key_toggle: keyOf("key_toggle"),
    taskbar: $("taskbar").checked,
    ai: $("ai").value,
    ai_auto: $("ai_auto").checked,
  };
}

// 変えたらすぐ保存する（スライダー・数字は動かし終わるのを少し待つ）
async function save() {
  clearTimeout(saveTimer);
  saveTimer = null;
  try {
    fill(await call("save_settings", { settings: collect() }));
    show("ok", "保存しました");
  } catch (e) {
    fail("保存できませんでした")(e);
    // 画面を今の設定に戻す（キーが使えなかったときなど）
    call("get_settings").then(fill, () => {});
  }
}
function saveSoon(ms = 300) {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(save, ms);
}

for (const r of document.querySelectorAll('input[name="color"]')) r.addEventListener("change", () => save());
$("opacity").addEventListener("input", (e) => {
  $("opacity-value").textContent = `${e.target.value}%`;
  saveSoon();
});
$("font_size").addEventListener("input", (e) => {
  $("font_size-value").textContent = `${e.target.value}px`;
  saveSoon();
});
for (const id of ["width", "height"]) $(id).addEventListener("change", () => save());
for (const id of ["position", "font", "on_top", "taskbar", "ai", "ai_auto"]) $(id).addEventListener("change", () => save());

$("autostart").addEventListener("change", async (e) => {
  try {
    e.target.checked = await call("set_autostart", { on: e.target.checked });
    show("ok", e.target.checked ? "Windows の起動時に開きます" : "自動では開きません");
  } catch (err) {
    e.target.checked = !e.target.checked;
    fail("自動起動を切り替えられませんでした")(err);
  }
});

// キーの欄：押したキーを「Ctrl+Alt+N」の形にする。Esc でやめる
const KEY_NAMES = { " ": "Space", Enter: "Enter", ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right" };
function keyName(e) {
  if (/^Key[A-Z]$/.test(e.code)) return e.code.slice(3);
  if (/^Digit[0-9]$/.test(e.code)) return e.code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(e.key)) return e.key;
  return KEY_NAMES[e.key] ?? null;
}
for (const id of ["key_new", "key_toggle"]) {
  const input = $(id);
  input.addEventListener("focus", () => {
    if (input.classList.contains("listening")) return;
    input.classList.add("listening");
    input.dataset.before = input.value;
    input.value = "キーを押す…（Esc でやめる）";
  });
  input.addEventListener("blur", () => {
    input.classList.remove("listening");
    if (input.value.endsWith("…（Esc でやめる）")) input.value = input.dataset.before;
  });
  input.addEventListener("keydown", (e) => {
    e.preventDefault();
    if (e.key === "Escape") {
      input.blur();
      return;
    }
    const key = keyName(e);
    if (!key) return; // 修飾キーだけ押している間は待つ
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(Boolean);
    if (mods.length < 2 || !(e.ctrlKey || e.altKey)) {
      show("error", "Ctrl・Alt・Shift のうち2つ以上（Ctrl か Alt を含む）と組み合わせてください");
      return;
    }
    const combo = [...mods, key].join("+");
    const other = keyOf(id === "key_new" ? "key_toggle" : "key_new");
    if (combo === other) {
      show("error", "もう一方と同じキーは使えません");
      return;
    }
    input.value = combo;
    input.dataset.before = combo;
    input.blur();
    save();
  });
}

// フォルダの .md を付箋として開く（今ある枚数を見せてから）
async function saveAdopt(on) {
  $("adopt-confirm").hidden = true;
  try {
    fill(await call("save_settings", { settings: { ...collect(), adopt: on } }));
    show("ok", "保存しました");
  } catch (e) {
    $("adopt").checked = view.settings.adopt;
    fail("切り替えられませんでした")(e);
  }
}
$("adopt").addEventListener("change", async (e) => {
  if (!e.target.checked) return saveAdopt(false);
  try {
    view = await call("get_settings"); // 枚数を数え直す
  } catch (err) {
    e.target.checked = false;
    return fail("フォルダを調べられませんでした")(err);
  }
  if (!view.adopt_count) return saveAdopt(true);
  e.target.checked = false;
  $("adopt-text").textContent = `フォルダの .md ${view.adopt_count} 枚が、付箋として開きます。`;
  $("adopt-confirm").hidden = false;
});
$("btn-adopt").addEventListener("click", () => saveAdopt(true));
$("btn-adopt-cancel").addEventListener("click", () => {
  $("adopt-confirm").hidden = true;
});

// 保存場所
let picked = null;
$("btn-pick").addEventListener("click", async () => {
  try {
    const p = await call("pick_notes_dir");
    if (!p) return;
    if (p.same) {
      show("ok", "今と同じフォルダです");
      return;
    }
    await confirmMove(p.path);
  } catch (e) {
    fail("フォルダを選べませんでした")(e);
  }
});
$("btn-default").addEventListener("click", () => confirmMove(null).catch(fail("保存場所を調べられませんでした")));
// path が null なら最初の場所
async function confirmMove(path) {
  fill(await call("get_settings")); // 枚数と、今の場所があるかを調べ直す
  picked = path;
  const to = path ?? view.default_dir;
  $("move-text").textContent = view.dir_missing
    ? `今の保存場所が見つからないので、付箋は移さずに、場所だけを「${to}」に変えます。そこに付箋と同じ名前の .md があれば、その付箋として開きます。`
    : `付箋 ${view.note_count} 枚を「${to}」へ移します。移したあとは、元の場所から消えます。` +
      (view.settings.adopt ? "同じフォルダを使うほかの端末からも消えます。移した先にある .md も付箋として開きます。" : "");
  $("btn-move").textContent = view.dir_missing ? "変える" : "移す";
  $("move-confirm").hidden = false;
}
$("btn-move-cancel").addEventListener("click", () => {
  $("move-confirm").hidden = true;
});
$("btn-move").addEventListener("click", async () => {
  $("btn-move").disabled = true;
  try {
    const r = await call("move_notes", { path: picked });
    fill(r.view);
    $("move-confirm").hidden = true;
    if (r.left) show("error", `移しましたが、元の場所に ${r.left} 枚残っています（消せませんでした）`);
    else show("ok", "保存場所を変えました");
  } catch (e) {
    fail("保存場所を変えられませんでした（付箋はそのままです）")(e);
  } finally {
    $("btn-move").disabled = false;
  }
});
$("btn-copy").addEventListener("click", () =>
  navigator.clipboard.writeText(view.mcp_command).then(() => show("ok", "コピーしました"), fail("コピーできませんでした")),
);
$("btn-open").addEventListener("click", () => call("open_notes_dir").catch(fail("フォルダを開けませんでした")));

// 消した付箋
function fmt(sec) {
  if (!sec) return "";
  const d = new Date(sec * 1000);
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}/${p(d.getMonth() + 1)}/${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
function titleOfHead(head) {
  const line = head.split("\n").map((l) => l.trim()).find((l) => l) ?? "";
  return line.replace(/^#+\s*/, "") || "（空の付箋）";
}
let trashSeq = 0;
async function loadTrash() {
  const seq = ++trashSeq;
  const ul = $("trash");
  let items = [];
  try {
    items = await call("list_trash");
  } catch (e) {
    fail("消した付箋を読めませんでした")(e);
  }
  if (seq !== trashSeq) return; // あとから読み直しが始まっていたら、そちらに任せる
  ul.replaceChildren();
  if (!items.length) {
    const li = document.createElement("li");
    li.className = "empty";
    li.textContent = "ありません";
    ul.append(li);
  }
  for (const it of items) {
    const li = document.createElement("li");
    const title = document.createElement("span");
    title.className = "t-title";
    title.textContent = it.title || titleOfHead(it.head);
    title.title = it.head;
    const date = document.createElement("span");
    date.className = "t-date";
    date.textContent = fmt(it.deleted);
    const btn = document.createElement("button");
    btn.textContent = "戻す";
    btn.addEventListener("click", async () => {
      btn.disabled = true;
      try {
        await call("restore_trash", { name: it.name });
        show("ok", "付箋に戻しました");
        loadTrash();
      } catch (e) {
        btn.disabled = false;
        fail("戻せませんでした")(e);
      }
    });
    li.append(title, date, btn);
    ul.append(li);
  }
  $("btn-empty").disabled = !items.length;
}

// 空にするのは2回押し（3秒で元に戻る）
let emptyArmed = null;
function disarmEmpty() {
  clearTimeout(emptyArmed);
  emptyArmed = null;
  $("btn-empty").textContent = "空にする";
  $("btn-empty").classList.remove("danger");
}
$("btn-empty").addEventListener("click", async () => {
  if (!emptyArmed) {
    $("btn-empty").textContent = view?.settings.adopt
      ? "もう一度押すと完全に消す（戻せません）"
      : "もう一度押すと完全に消す（貼ってあった画像も。戻せません）";
    $("btn-empty").classList.add("danger");
    emptyArmed = setTimeout(disarmEmpty, 3000);
    return;
  }
  disarmEmpty();
  try {
    const n = await call("empty_trash");
    show("ok", `${n} 枚を完全に消しました`);
  } catch (e) {
    fail("空にできませんでした")(e);
  }
  loadTrash();
});

// ほかの所から付箋を消したとき用に、前に出たら一覧を読み直す
window.addEventListener("focus", () => {
  loadTrash();
  // 保存場所をつなぎ直したかもしれないので、知らせも直す（動かしている途中の値は上書きしない）
  if (!saveTimer) call("get_settings").then((v) => { if (!saveTimer) { view = v; $("dir-missing").hidden = !v.dir_missing; $("btn-open").disabled = v.dir_missing; } }, () => {});
});

(async () => {
  try {
    fill(await call("get_settings"));
  } catch (e) {
    fail("設定を読めませんでした")(e);
  }
  loadTrash();
})();

// Tauri の外（ブラウザでの見た目確認）用の仮の中身
function preview(cmd) {
  const settings = {
    color: "yellow", opacity: 1, width: 300, height: 300, on_top: false, position: "cascade",
    font: "system", font_size: 14, key_new: "Ctrl+Alt+N", key_toggle: "Ctrl+Alt+H", taskbar: true, adopt: false, ai: "own", ai_auto: false,
  };
  const v = { settings, notes_dir: "C:\\Users\\you\\AppData\\Roaming\\com.nshkanago.fusenmark\\notes", is_default_dir: true, dir_missing: false, note_count: 3, default_dir: "C:\\Users\\you\\AppData\\Roaming\\com.nshkanago.fusenmark\\notes", adopt_count: 0, adopt_max: 50, too_many: 0, autostart: true, mcp_command: 'claude mcp add --scope user fusenmark -- "C:\\Fusenmark.exe" --mcp', key_new_ok: true, key_toggle_ok: true };
  const now = Math.floor(Date.now() / 1000);
  const answers = {
    get_settings: v,
    save_settings: v,
    list_trash: [
      { name: "買い物-1796950000.md", head: "# 買い物\n牛乳", deleted: now - 3600 },
      { name: "付箋-1796940000.md", head: "", deleted: now - 86400 },
    ],
  };
  return cmd in answers ? Promise.resolve(answers[cmd]) : Promise.reject("（プレビューでは使えません）");
}
