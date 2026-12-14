# Fusenmark（開発名 md-fusen）

- 正本の仕様：`docs/spec.md`。設計判断：`docs/decisions/`。
- 構成：`src/markdown.js`（自前の Markdown 変換。入力はすべてエスケープしてから整える。外部ライブラリを足さない）、`src/main.js`（付箋1枚の画面）、`src-tauri/src/store.rs`（保存）、`src-tauri/src/lib.rs`（ウィンドウ・トレイ・コマンド）、`src-tauri/src/ai.rs`・`mcp.rs`（AI の窓口）。
- 完了の定義：`npm test`・`npm run test:rust`・`npm run build` が通り、実機で `scripts/e2e.mjs write` → 再起動 → `check` が OK。
- ウィンドウを作る Tauri コマンドは async にする（同期だと Windows で新しいウィンドウが空白のまま固まる）。窓の処理の途中で呼ばれる所（single-instance・トレイ・メニュー）から窓を出すときは、別の糸から行う。
- 保存形式（`notes.json` の項目・`.md` の置き場所）を変えるのは、既存の付箋が読めなくなる変更なので、作者の承認が要る。
- push・配布・公開は作者が行う。
