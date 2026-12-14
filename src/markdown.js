// Markdown → HTML の変換（付箋用の小さな自前実装。依存なし）。
// 安全のため、入力はすべてエスケープしてから整える。HTML タグは文字として出す。
// チェックボックスには元の文の行番号（0 始まり）を data-line に入れ、toggleTask で切り替える。

const ESC = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };

export function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ESC[c]);
}

const ALLOWED_URL = /^(https?:\/\/|mailto:)/i;

export function isAllowedUrl(url) {
  return ALLOWED_URL.test(String(url).trim());
}

// 太字・斜体・取り消し線（エスケープ済みの文に使う）
function emphasis(s) {
  return s
    .replace(/\*\*\*(?=\S)(.+?)\*\*\*/g, "<strong><em>$1</em></strong>")
    .replace(/\*\*(?=\S)(.+?)\*\*/g, "<strong>$1</strong>")
    // __x__ は語の途中（__init__ など）では太字にしない
    .replace(/(^|[^\p{L}\p{N}_])__(?=\S)(.+?)__(?![\p{L}\p{N}_])/gu, "$1<strong>$2</strong>")
    .replace(/~~(.+?)~~/g, "<del>$1</del>")
    .replace(/\*([^*\s](?:[^*]*?[^*\s])?)\*/g, "<em>$1</em>");
}

// URL として拾う文字（ASCII だけ。「。」「、」などの日本語の記号の手前で止める）
const URL_CHARS = /https?:\/\/[A-Za-z0-9\-._~:/?#@!$&'*+,;=%]+/;
const AUTOLINK = new RegExp(`(^|[^A-Za-z0-9])(${URL_CHARS.source})`, "g");

// 付箋に貼った画像（保存場所の images の中だけ。Web の画像は読み込まない）
const IMAGE = /!\[([^\]]*)\]\(images\/([^)\s/\\]+\.(?:png|jpe?g|gif|webp))\)/gi;

// 行内の書式（コード・リンク・太字・斜体・取り消し線）。
export function renderInline(text) {
  const slots = [];
  const keep = (html) => `\u0000${slots.push(html) - 1}\u0000`;
  let s = escapeHtml(String(text).replace(/\u0000/g, ""));

  s = s.replace(/`([^`]+)`/g, (_, code) => keep(`<code>${code}</code>`));
  // 中身は main.js があとから入れる（data-image の名前で読み込む）
  s = s.replace(IMAGE, (_, alt, name) =>
    keep(`<img class="image" data-image="${name}" alt="${alt.replace(/\u0000\d+\u0000/g, "")}" draggable="false">`),
  );
  s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (all, label, url) =>
    isAllowedUrl(url) ? keep(`<a href="${url}">${emphasis(label)}</a>`) : emphasis(label),
  );
  s = s.replace(AUTOLINK, (_, pre, url) => {
    // 文末の句読点はリンクに含めない
    const tail = url.match(/[.,;:!?']+$/)?.[0] ?? "";
    const u = tail ? url.slice(0, -tail.length) : url;
    return pre + keep(`<a href="${u}">${u}</a>`) + tail;
  });
  s = emphasis(s);

  // 退避した部分の中にさらに退避したもの（リンクの文字の中のコードなど）があるので、残らなくなるまで戻す
  for (let n = 0; n < 5 && /\u0000\d+\u0000/.test(s); n++) {
    s = s.replace(/\u0000(\d+)\u0000/g, (_, i) => slots[Number(i)]);
  }
  return s;
}

const RE = {
  fence: /^\s*```/,
  // 末尾の # は前に空白があるときだけ飾りとして消す（# C# は「C#」のまま）
  heading: /^(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/,
  hr: /^\s*([-*_])(\s*\1){2,}\s*$/,
  quote: /^\s*>\s?(.*)$/,
  list: /^(\s*)([-*+]|\d+[.)])\s+(.*)$/,
  task: /^\[( |x|X)\]\s+(.*)$/,
  tableSep: /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/,
};

function isBlockStart(line, next) {
  return (
    RE.fence.test(line) ||
    RE.heading.test(line) ||
    RE.hr.test(line) ||
    RE.quote.test(line) ||
    RE.list.test(line) ||
    (line.includes("|") && next !== undefined && RE.tableSep.test(next) && next.includes("-"))
  );
}

function splitRow(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|")) s = s.slice(0, -1);
  return s.split("|").map((c) => c.trim());
}

function renderTable(lines, i) {
  const head = splitRow(lines[i]);
  const aligns = splitRow(lines[i + 1]).map((c) =>
    c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : "",
  );
  const cell = (tag, c, k) => {
    // 揃えは class で付ける（CSP で style 属性を許さないため）
    const a = aligns[k] ? ` class="al-${aligns[k]}"` : "";
    return `<${tag}${a}>${renderInline(c)}</${tag}>`;
  };
  let html = "<table><thead><tr>" + head.map((c, k) => cell("th", c, k)).join("") + "</tr></thead><tbody>";
  i += 2;
  while (i < lines.length && lines[i].includes("|") && lines[i].trim() !== "") {
    const row = splitRow(lines[i]);
    html += "<tr>" + head.map((_, k) => cell("td", row[k] ?? "", k)).join("") + "</tr>";
    i++;
  }
  return [html + "</tbody></table>", i];
}

function renderListItems(items, i) {
  const base = items[i].indent;
  const tag = items[i].ordered ? "ol" : "ul";
  let html = `<${tag}>`;
  while (i < items.length && items[i].indent >= base) {
    const item = items[i];
    const t = item.text.match(RE.task);
    if (t) {
      const checked = t[1] !== " " ? " checked" : "";
      html += `<li class="task"><input type="checkbox" data-line="${item.line}"${checked}> <span>${renderInline(t[2])}</span>`;
    } else {
      html += `<li>${renderInline(item.text)}`;
    }
    i++;
    if (i < items.length && items[i].indent > item.indent) {
      const [sub, next] = renderListItems(items, i);
      html += sub;
      i = next;
    }
    html += "</li>";
  }
  return [html + `</${tag}>`, i];
}

function renderLines(lines, offset) {
  let html = "";
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];

    if (line.trim() === "") {
      i++;
      continue;
    }

    if (RE.fence.test(line)) {
      const body = [];
      i++;
      while (i < lines.length && !RE.fence.test(lines[i])) body.push(lines[i++]);
      i++; // 閉じの ``` を飛ばす（なければ最後まで）
      html += `<pre><code>${escapeHtml(body.join("\n"))}</code></pre>`;
      continue;
    }

    const h = line.match(RE.heading);
    if (h) {
      const n = h[1].length;
      html += `<h${n}>${renderInline(h[2])}</h${n}>`;
      i++;
      continue;
    }

    if (RE.hr.test(line)) {
      html += "<hr>";
      i++;
      continue;
    }

    if (RE.quote.test(line)) {
      const start = i;
      const body = [];
      while (i < lines.length && RE.quote.test(lines[i])) body.push(lines[i++].match(RE.quote)[1]);
      html += `<blockquote>${renderLines(body, offset + start)}</blockquote>`;
      continue;
    }

    if (line.includes("|") && i + 1 < lines.length && RE.tableSep.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      const [t, next] = renderTable(lines, i);
      html += t;
      i = next;
      continue;
    }

    if (RE.list.test(line)) {
      const items = [];
      while (i < lines.length && RE.list.test(lines[i])) {
        const m = lines[i].match(RE.list);
        items.push({
          indent: m[1].replace(/\t/g, "    ").length,
          ordered: /\d/.test(m[2]),
          text: m[3],
          line: offset + i,
        });
        i++;
      }
      let k = 0;
      while (k < items.length) {
        const [l, next] = renderListItems(items, k);
        html += l;
        k = next;
      }
      continue;
    }

    const para = [line];
    i++;
    while (i < lines.length && lines[i].trim() !== "" && !isBlockStart(lines[i], lines[i + 1])) para.push(lines[i++]);
    html += `<p>${para.map((p) => renderInline(p.trim())).join("<br>")}</p>`;
  }
  return html;
}

export function normalize(src) {
  return String(src ?? "").replace(/\r\n?/g, "\n");
}

export function render(src) {
  return renderLines(normalize(src).split("\n"), 0);
}

// 指定行のチェックボックス（- [ ] / - [x]）を切り替えた文を返す。該当しなければそのまま返す。
export function toggleTask(src, line) {
  const lines = normalize(src).split("\n");
  const m = lines[line]?.match(/^((?:\s*>\s?)*\s*(?:[-*+]|\d+[.)])\s+\[)( |x|X)(\].*)$/);
  if (!m) return normalize(src);
  lines[line] = m[1] + (m[2] === " " ? "x" : " ") + m[3];
  return lines.join("\n");
}

// タスクバーに出す題名：最初の空でない行から Markdown の記号を外したもの（なければ「付箋」）
export function titleOf(src, max = 30) {
  const line = normalize(src).split("\n").map((l) => l.replace(/!\[[^\]]*\]\([^)]*\)/g, "").trim()).find((l) => l && !/^```/.test(l));
  if (!line) return "付箋";
  const t = line
    .replace(/^(#{1,6}\s+|>\s*|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+)/, "")
    .replace(/[*_~`]/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .trim();
  if (!t) return "付箋";
  return t.length > max ? t.slice(0, max) + "…" : t;
}

// 表示中にダブルクリックした語から、編集欄の文字入力の位置を決める。
// word：選ばれた語、k：表示の文でその語より前に同じ語が何回出たか。元の文で k+1 回目の語の先頭を返す。
// 見つからなければ null。
export function caretFor(src, word, k) {
  const text = normalize(src);
  if (!word) return null;
  let at = -1;
  for (let n = 0; n <= k; n++) {
    at = text.indexOf(word, at + 1);
    if (at < 0) return n > 0 ? text.lastIndexOf(word) : null;
  }
  return at;
}

// Shift+Tab：選んだ行（または文字入力の位置の行）の先頭の空白を2つまで消す。[新しい文, 新しい開始, 新しい終わり] を返す。
export function outdent(value, start, end) {
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const lines = value.slice(lineStart, end).split("\n");
  let removedFirst = 0;
  let removedAll = 0;
  const out = lines.map((l, i) => {
    const m = l.match(/^( {1,2}|\t)/);
    const r = m ? m[0].length : 0;
    if (i === 0) removedFirst = r;
    removedAll += r;
    return l.slice(r);
  });
  const next = value.slice(0, lineStart) + out.join("\n") + value.slice(end);
  return [next, Math.max(lineStart, start - removedFirst), Math.max(lineStart, end - removedAll)];
}
