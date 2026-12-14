import { test } from "node:test";
import assert from "node:assert/strict";
import { render, renderInline, toggleTask, isAllowedUrl, normalize, titleOf, caretFor, outdent } from "../src/markdown.js";

test("見出し", () => {
  assert.equal(render("# 大\n### 小"), "<h1>大</h1><h3>小</h3>");
});

test("太字・斜体・取り消し線・インラインコード", () => {
  assert.equal(
    renderInline("**太** *斜* ~~消~~ `a*b*c`"),
    "<strong>太</strong> <em>斜</em> <del>消</del> <code>a*b*c</code>",
  );
});

test("リストの入れ子と番号つき", () => {
  assert.equal(
    render("- a\n  - b\n- c\n\n1. x\n2. y"),
    "<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul><ol><li>x</li><li>y</li></ol>",
  );
});

test("チェックボックスに行番号が入る", () => {
  const html = render("# ToDo\n- [ ] 買う\n- [x] 済んだ");
  assert.match(html, /<input type="checkbox" data-line="1"> <span>買う<\/span>/);
  assert.match(html, /<input type="checkbox" data-line="2" checked> <span>済んだ<\/span>/);
});

test("チェックボックスの切り替え", () => {
  const src = "- [ ] a\n  - [X] b\n1. [ ] c\nふつうの行";
  assert.equal(toggleTask(src, 0), "- [x] a\n  - [X] b\n1. [ ] c\nふつうの行");
  assert.equal(toggleTask(src, 1), "- [ ] a\n  - [ ] b\n1. [ ] c\nふつうの行");
  assert.equal(toggleTask(src, 2), "- [ ] a\n  - [X] b\n1. [x] c\nふつうの行");
  assert.equal(toggleTask(src, 3), src); // チェックボックスでない行は変えない
  assert.equal(toggleTask(src, 99), src);
});

test("引用の中のチェックボックスも元の行を指す", () => {
  const src = "前\n> - [ ] 引用の中";
  assert.match(render(src), /data-line="1"/);
  assert.equal(toggleTask(src, 1), "前\n> - [x] 引用の中");
});

test("コードブロックは中身をそのまま出す", () => {
  assert.equal(
    render("```js\nconst a = 1 < 2 && **b**;\n```"),
    "<pre><code>const a = 1 &lt; 2 &amp;&amp; **b**;</code></pre>",
  );
});

test("閉じていないコードブロックは最後まで", () => {
  assert.equal(render("```\nx\ny"), "<pre><code>x\ny</code></pre>");
});

test("表", () => {
  assert.equal(
    render("| 名前 | 数 |\n|:--|--:|\n| りんご | 3 |\n| みかん |"),
    '<table><thead><tr><th class="al-left">名前</th><th class="al-right">数</th></tr></thead>' +
      '<tbody><tr><td class="al-left">りんご</td><td class="al-right">3</td></tr>' +
      '<tr><td class="al-left">みかん</td><td class="al-right"></td></tr></tbody></table>',
  );
});

test("リンクと URL の自動リンク", () => {
  assert.equal(
    renderInline("[公式](https://example.com/a?b=1&c=2) と https://example.org"),
    '<a href="https://example.com/a?b=1&amp;c=2">公式</a> と <a href="https://example.org">https://example.org</a>',
  );
});

test("javascript: のリンクは作らない", () => {
  assert.ok(!renderInline("[x](javascript:alert(1))").includes("<a"));
  assert.equal(renderInline("[x](javascript:alert)"), "x");
  assert.equal(isAllowedUrl("JavaScript:alert(1)"), false);
  assert.equal(isAllowedUrl("mailto:a@example.com"), true);
});

test("HTML は文字として出す", () => {
  const html = render('<img src=x onerror="alert(1)">\n<script>alert(1)</script>');
  assert.ok(!html.includes("<img"));
  assert.ok(!html.includes("<script"));
  assert.match(html, /&lt;img src=x onerror=&quot;alert\(1\)&quot;&gt;/);
});

test("リンクの文字に引用符を入れても属性から出られない", () => {
  const html = renderInline('[a](https://x.com/"onmouseover="alert(1))');
  assert.ok(!/href="[^"]*"onmouseover/.test(html));
});

test("段落の改行は <br>、引用・区切り線", () => {
  assert.equal(render("一行目\n二行目\n\n> 引用\n\n---"), "<p>一行目<br>二行目</p><blockquote><p>引用</p></blockquote><hr>");
});

test("改行コードは \\n にそろえる", () => {
  assert.equal(normalize("a\r\nb\rc"), "a\nb\nc");
  assert.equal(normalize(undefined), "");
});

test("NUL 文字を入れても壊れない", () => {
  assert.equal(renderInline("a\u00000\u0000b"), "a0b");
});

test("タスクバーの題名は最初の行から記号を外す", () => {
  assert.equal(titleOf("# 今日のメモ\n本文"), "今日のメモ");
  assert.equal(titleOf("\n\n- [ ] **牛乳**を買う"), "牛乳を買う");
  assert.equal(titleOf("[公式](https://example.com) を見る"), "公式 を見る");
  assert.equal(titleOf(""), "付箋");
  assert.equal(titleOf("```\ncode"), "code");
  assert.equal(titleOf("あ".repeat(40)), "あ".repeat(30) + "…");
});

test("見出しの末尾の # は空白があるときだけ消す", () => {
  assert.equal(render("# C#"), "<h1>C#</h1>");
  assert.equal(render("## 題 ##"), "<h2>題</h2>");
});

test("語の途中の __ は太字にしない（GitHub と同じ）、*** は太字＋斜体", () => {
  // 単独の __init__ は GitHub でも太字になるので合わせる。名前として書くときは `__init__` とコードにする
  assert.equal(renderInline("__太字__ と `__init__`"), "<strong>太字</strong> と <code>__init__</code>");
  assert.equal(renderInline("snake_case__name__x"), "snake_case__name__x");
  assert.equal(renderInline("***強い***"), "<strong><em>強い</em></strong>");
});

test("URL は日本語の句読点の手前で止める", () => {
  assert.equal(
    renderInline("見て https://example.com/a?b=1。次へ"),
    '見て <a href="https://example.com/a?b=1">https://example.com/a?b=1</a>。次へ',
  );
  assert.equal(
    renderInline("(https://example.com).")
      .includes('<a href="https://example.com">'),
    true,
  );
  assert.equal(renderInline("URL: https://example.com."), 'URL: <a href="https://example.com">https://example.com</a>.');
});

test("リンクの文字の中のコード・太字も整う", () => {
  assert.equal(
    renderInline("[`npm test` を **見る**](https://example.com)"),
    '<a href="https://example.com"><code>npm test</code> を <strong>見る</strong></a>',
  );
  assert.ok(!/\u0000/.test(renderInline("[`a`](https://x.com) `b`")));
});

test("ダブルクリックした語の位置を元の文から探す", () => {
  const src = "# メモ\n牛乳を買う\n- [ ] 牛乳";
  assert.equal(caretFor(src, "牛乳", 0), src.indexOf("牛乳"));
  assert.equal(caretFor(src, "牛乳", 1), src.lastIndexOf("牛乳"));
  assert.equal(caretFor(src, "牛乳", 5), src.lastIndexOf("牛乳"));
  assert.equal(caretFor(src, "ない", 0), null);
  assert.equal(caretFor(src, "", 0), null);
});

test("Shift+Tab で行頭の空白を2つ消す", () => {
  assert.deepEqual(outdent("a\n    - b", 6, 6), ["a\n  - b", 4, 4]);
  assert.deepEqual(outdent("  x\n  y", 0, 7), ["x\ny", 0, 3]);
  assert.deepEqual(outdent("x", 1, 1), ["x", 1, 1]);
});

test("画像は images フォルダの中だけを出す", () => {
  const html = render("![図](images/fusen-1.png)\n![x\"y<b>](images/a.JPG)");
  assert.match(html, /<img class="image" data-image="fusen-1.png" alt="図"/);
  assert.match(html, /alt="x&quot;y&lt;b&gt;"/);
  for (const bad of ["![a](https://example.com/a.png)", "![a](images/../a.png)", "![a](images/a.svg)", "![a](file:///a.png)", "`![a](images/a.png)`"]) {
    assert.ok(!render(bad).includes("<img"), bad);
  }
  assert.ok(!render('![`x" onerror=1`](images/a.png)').includes('" onerror'));
  assert.equal(titleOf("![図](images/a.png)\n\n会議"), "会議");
});
