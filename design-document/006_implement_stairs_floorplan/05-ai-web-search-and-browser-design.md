# 05. アプリ内 AI チャット向け Web 検索・ページ参照・AI ブラウザ選定設計（Phase 5）

本書は、アプリ内 AI チャットが「最新の住宅トレンド・補助金制度・主要メーカー最新設備仕様・特定家電/家具（乾燥機・無印/ニトリ/IKEA 等）の実寸法」を自律的に参照するための Web 検索・ページ取得アーキテクチャおよび技術選定を定める。

---

## 1. 現状の事実と課題

- 現行の `crates/hap-ai/src/providers/` および `tool_definitions_for_mode` には **Web 検索・Web ページ取得ツールが未実装**。
- そのため最新設備カタログ・特定家電/家具の実寸・最新補助金・施主が貼った参考 URL の内容を参照できない。

---

## 2. 技術選定・AI ブラウザ比較（Win / macOS / Linux × BYOK 施主向け）

選定基準：①インストーラ肥大化（Chromium 同梱 +200MB 超）回避、②将来の Rust GPUI 移行に備え Tauri WebView 依存回避、③BYOK 運用での追加導入負荷最小化。

| 方式・技術 | Win/macOS/Linux 対応 | 追加同梱サイズ / 導入負荷 | JS 描画ページ対応 | 採用判断 |
| :--- | :---: | :---: | :---: | :--- |
| **① LLM プロバイダ内蔵ネイティブ Web Search**<br>（Gemini Google Search Grounding / OpenAI `web_search` / Anthropic `web_search`） | **完全対応** | **0 MB**（既存 BYOK キーのまま利用可） | プロバイダ側で対応 | **【最優先採用：第 1 層】**<br>最新トレンド・家具/家電寸法・メーカー検索の大部分を追加設定ゼロでカバー。 |
| **② AI 向け Search API（BYOK 任意）**<br>（**Tavily Search API** / **Brave Search API**） | **完全対応** | **0 MB**（Rust `reqwest` から直接呼出、無料枠あり） | Tavily Extract は対応 | **【採用：第 2 層】**<br>ローカル LLM・OpenRouter・CLI 等プロバイダ内蔵検索がない環境でも構造化 Markdown で検索可能。 |
| **③ Rust 軽量 HTTP 取得 (`web_fetch`)**<br>（`reqwest` + HTML→Markdown 本文抽出） | **完全対応** | **< 1 MB**（純 Rust クレート） | 静的 HTML のみ | **【採用：第 2 層】**<br>施主が貼った特定 URL や検索ヒットページの詳細寸法表を低レイテンシ取得。 |
| **④ OS 標準インストール済み Chrome/Edge への CDP Headless 連携**（`chromiumoxide` 等） | **完全対応**<br>（Win は Edge 標準搭載） | **0 MB**（既存ブラウザ検出時のみ任意利用、GPUI 互換） | **完全対応** | **【任意拡張：第 3 層（Phase 5B）】**<br>SPA / JS 描画が必須なメーカーカタログ・EC 家具ページ向けフォールバック。 |
| **⑤ Tauri 非表示 WebView での DOM 取得** | 対応 | 0 MB | 対応 | **【不採用】**<br>Tauri 層へ業務ロジックが漏れ、`AGENTS.md` §4（将来の GPUI 載せ替え）と抵触。 |
| **⑥ Lightpanda（AI 専用軽量ブラウザ）** | **Windows ネイティブ非対応**<br>（WSL2 / Docker 必須） | Linux/macOS は軽量だが Win 導入負荷大 | 対応（V8） | **【標準不採用】**<br>Windows 一般施主向け標準バックエンドには不適（将来 Linux/macOS パワーユーザー向け任意 CDP 接続先としては許容）。 |
| **⑦ Playwright / Chromium バイナリ同梱** | 対応 | **+200〜300 MB**（過大） | 完全対応 | **【不採用】**<br>配布サイズ・メモリ・セキュリティ更新コストが過大。 |

---

## 3. 推奨アーキテクチャ（2 段階・3 層フォールバック）

すべての通信・HTML 抽出・安全隔離を **`crates/hap-ai/src/web_research.rs`**（Rust Core）に集約し、トレイト `WebResearchBackend` で抽象化する。

```mermaid
flowchart LR
    AI["AI チャット (hap-ai)"]
    L1["第1層: プロバイダ内蔵 Web Search\n(Gemini Grounding / OpenAI / Anthropic)"]
    L2["第2層: Rust ツール web_search / web_fetch\n(Tavily / Brave BYOK + reqwest HTML->MD)"]
    L3["第3層 (Phase 5B 任意): JS ページ取得\n(Tavily Extract または OS既存 Edge/Chrome CDP)"]
    SEC["安全隔離レイヤー\n(SSRF防御 / サイズ上限 / Untrusted境界タグ)"]

    AI -->|内蔵検索対応プロバイダ| L1
    AI -->|ツール呼出 / 非対応プロバイダ| L2
    L2 -->|JS描画が必要なURL時| L3
    L1 --> SEC
    L2 --> SEC
    L3 --> SEC
    SEC -->|引用URL付きコンテキスト| AI
```

### 3.1 Phase 5A（初期実装）
1. **プロバイダ内蔵 Web Search（`AiSettings.web_search.enable_provider_native_search`、既定 `true`）**:
   - **Gemini**: `google_search` Grounding 有効化＋`groundingMetadata.groundingChunks` から引用抽出。
   - **OpenAI / Anthropic**: 対応モデルでネイティブ `web_search` 有効化＋引用抽出。
   - ※ Stage 3（Blueprint 厳格 JSON ツール呼出）およびレビュー AI（Read-Only）では自動 OFF とし、**ヒアリング・相談・仕様調査ターンでのみ有効化** する。
2. **Rust Core Read-Only 狭ツール `web_search` & `web_fetch`**:
   - `web_search(query, max_results)`: Vault 登録済みの Tavily / Brave API キーを使用。
   - `web_fetch(url)`: 特定 URL を `reqwest` で取得し HTML を本文・寸法表テキストへ変換。
3. **進捗表示は M1.5a-2 実装済みの `AiActivityItem` をそのまま流用**:
   - 検索・取得の実行状態・クエリ・ヒット件数を既存の **`AiActivityItem`（`kind: ToolCall`、`AiActivityGroup.tsx` で自動折りたたみ表示）** として配信し、新規の進捗 UI は作らない。

### 3.2 Phase 5B（JS 描画必須ページ対応・任意拡張）
- CSR ページで `web_fetch` から本文が取得できない場合のみ、**Tavily Extract** または **ローカル既存 Edge / Chrome の Headless CDP 接続**（明示設定 ON 時のみ・アプリ同梱ゼロ・GPUI 互換）へフォールバック。

---

## 4. セキュリティ・安全装置設計（`in-app-ai-architecture.md` 準拠）

1. **SSRF 防御（Rust 側強制）**: `https://` のみ許可（`file://`, `localhost`, `127.0.0.1`, `::1`, プライベート IP 帯・リンクローカルへの接続およびリダイレクトを完全拒否）。タイムアウト 10 秒・最大 2MB・LLM 投入テキスト上限 8,000 文字。
2. **プロンプトインジェクション隔離**: `<untrusted_web_content source_url="..."> ... </untrusted_web_content>` で隔離し、外部 Web テキストからの命令実行・ロック解除・無断上書きを禁止（既存のロック保護・承認フローは 100% バイパス不可）。
3. **透明性・引用表示 & プライバシー**: 既存 `AiSettingsModal.tsx` に「Web 検索を許可する」トグル＋任意の Tavily / Brave API キー登録枠（既存 Vault 暗号化保存）を追加。検索実行ターンではチャットメッセージ下部に参照元タイトル＆URL リスト（`citations: Vec<WebCitation>`）を表示。
4. **コスト・ループ制御**: 1 ターンあたりの `web_search` / `web_fetch` 呼び出し上限を最大 3 回に有界化。

---

## 5. テスト計画（Phase 5）
- `T-WEB-01`: `web_fetch` の SSRF 防御（`localhost` / プライベート IP / `file://` / 302 リダイレクト遮断）。
- `T-WEB-02`: モック HTTP サーバでの HTML テーブル抽出・`<untrusted_web_content>` 隔離・文字数上限トリミング。
- `T-WEB-03`: 取得本文内のインジェクション文言でロック保護・承認フローが突破されないこと。
- `T-WEB-04`: 既存 `AiActivityItem` への検索アクティビティ記録および `citations` の ViewModel / UI 表示確認。
