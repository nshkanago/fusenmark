// 実機の付箋アプリを WebView2 のリモートデバッグ経由で操作して確かめる。
// 使い方（PowerShell）:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333"
//   Start-Process .\src-tauri\target\release\md-fusen.exe
//   node scripts/e2e.mjs write   … 書いて表示・チェック・色・最前面を操作
//   （アプリを終了して起動し直す）
//   node scripts/e2e.mjs check   … 再起動後も残っているか確かめる
const PORT = process.env.CDP_PORT || 9333;
const mode = process.argv[2] || "check";

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("付箋のページが見つかりません");

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let seq = 0;
const pending = new Map();
ws.addEventListener("message", (e) => {
  const msg = JSON.parse(e.data);
  if (pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
});
function evaluate(expression) {
  const id = ++seq;
  ws.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
  return new Promise((r) => pending.set(id, r)).then((m) => {
    if (m.result?.exceptionDetails) throw new Error(JSON.stringify(m.result.exceptionDetails));
    return m.result?.result?.value;
  });
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const SAMPLE = [
  "# 今日のメモ",
  "**太字** と *斜体* と `code`",
  "- [ ] 牛乳を買う",
  "- [ ] 本を返す",
  "",
  "| 項目 | 数 |",
  "|---|--:|",
  "| りんご | 3 |",
  "",
  "```",
  "<script>alert(1)</script>",
  "```",
  "[公式](https://example.com)",
].join("\n");

if (mode === "write") {
  await evaluate(`(() => {
    const v = document.getElementById("view");
    v.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    const ed = document.getElementById("editor");
    ed.value = ${JSON.stringify(SAMPLE)};
    ed.dispatchEvent(new Event("input", { bubbles: true }));
    ed.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  })()`);
  await sleep(600);
  await evaluate(`document.querySelector('#view input[data-line="2"]').click()`);
  await evaluate(`document.querySelector('.swatch[data-color="pink"]').click()`);
  await evaluate(`document.getElementById("btn-top").click()`);
  await sleep(600);
}

const state = await evaluate(`(() => {
  const v = document.getElementById("view");
  return {
    editorHidden: document.getElementById("editor").hidden,
    h1: v.querySelector("h1")?.textContent,
    strong: !!v.querySelector("strong"),
    em: !!v.querySelector("em"),
    code: !!v.querySelector("code"),
    checked: [...v.querySelectorAll("input[type=checkbox]")].map((c) => c.checked),
    tableCells: [...v.querySelectorAll("td")].map((c) => c.textContent),
    pre: v.querySelector("pre")?.textContent,
    scriptInjected: !!v.querySelector("script"),
    link: v.querySelector("a")?.getAttribute("href"),
    bodyClass: document.body.className,
    onTop: document.getElementById("btn-top").classList.contains("on"),
  };
})()`);
console.log(JSON.stringify(state, null, 2));

const ok =
  state.h1 === "今日のメモ" &&
  state.strong && state.em && state.code &&
  JSON.stringify(state.checked) === "[true,false]" &&
  state.tableCells.join(",") === "りんご,3" &&
  state.pre === "<script>alert(1)</script>" &&
  !state.scriptInjected &&
  state.link === "https://example.com" &&
  state.bodyClass === "color-pink" &&
  state.onTop === true;
console.log(ok ? "OK" : "NG");
ws.close();
process.exit(ok ? 0 : 1);
