# 05. アプリ内 AI チャット向け Web 検索・ページ参照・セキュリティ設計（Slice D）

本書は、**Slice D** として、アプリ内 AI チャットが「最新の住宅トレンド・補助金制度・主要メーカー最新設備仕様・特定家電/家具の実寸法」を安全に参照するための Web 検索・ページ取得アーキテクチャおよびセキュリティ要件を定める。

---

## 1. 現状の事実と課題

- 現行の `crates/hap-ai/src/providers/` および `tool_definitions_for_mode` には **Web 検索・Web ページ取得ツールが未実装**。
- そのため最新設備カタログ・特定家電/家具の実寸・最新補助金・施主が貼った参考 URL の内容を参照できない。

---

## 2. 技術選定（Win / macOS / Linux × BYOK 施主向け・セキュリティ重視）

選定基準：①インストーラ肥大化回避、②将来の Rust GPUI 移行に備え Tauri WebView 依存回避、③**ローカル攻撃面（JS 実行による SSRF 迂回等）を増やさないこと**、④BYOK 運用での導入負荷最小化。

| 方式・技術 | Win/macOS/Linux 対応 | 追加同梱サイズ / 導入負荷 | JS 描画ページ対応 | 採用判断 |
| :--- | :---: | :---: | :---: | :--- |
| **① LLM プロバイダ内蔵ネイティブ Web Search**<br>（Gemini Google Search Grounding / OpenAI `web_search` / Anthropic `web_search`） | **完全対応** | **0 MB**（既存 BYOK キー利用、既定 OFF オプトイン） | プロバイダ側で対応 | **【採用：第 1 層】**<br>最新トレンド・家具/家電寸法・メーカー検索の大部分を追加契約ゼロでカバー。 |
| **② AI 向け Search API（BYOK 任意）**<br>（**Tavily Search API / Tavily Extract** / **Brave Search API**） | **完全対応** | **0 MB**（Rust `reqwest` から直接呼出、無料枠あり） | **Tavily Extract はクラウド側で対応** | **【採用：第 2 層】**<br>ローカル LLM・OpenRouter・CLI 等でも利用可。JS 必須ページもクライアント負荷・ローカル JS 実行リスクなしで取得可能。 |
| **③ Rust 軽量 HTTP 取得 (`web_fetch`)**<br>（`reqwest` + DNS Rebinding 防御 + HTML→Markdown 本文抽出） | **完全対応** | **< 1 MB**（純 Rust クレート） | 静的 HTML のみ | **【採用：第 2 層】**<br>施主が貼った特定 URL や検索ヒットページの詳細寸法表を低レイテンシ取得。 |
| **④ OS 既存 Chrome/Edge Headless CDP 連携（`chromiumoxide` 等）** | 対応 | 保守負荷大（検出・プロセス管理・AV誤検知） | 対応 | **【不採用（006 除外）】**<br>YAGNI であるうえ、**外部ページ内 JS が `fetch('http://127.0.0.1:...')` 等を実行して Rust 側 SSRF 防御を迂回する攻撃面** を生むため採用しない。 |
| **⑤ Tauri 非表示 WebView での DOM 取得** | 対応 | 0 MB | 対応 | **【不採用】**<br>Tauri 層へ業務ロジックが漏れ、`AGENTS.md` §4（将来の GPUI 載せ替え）と抵触。 |
| **⑥ Lightpanda / Chromium バイナリ同梱** | Lightpanda は Win 非対応、Chromium は +200MB 超 | 過大 | 対応 | **【不採用】**<br>クロスプラットフォーム一般施主向けデスクトップアプリ標準には不適。 |

---

## 3. アーキテクチャ（2 層構成・安全完結型）

すべての通信・HTML 抽出・DNS/SSRF 防御・安全隔離を **`crates/hap-ai/src/web_research.rs`**（Rust Core）に集約し、トレイト `WebResearchBackend` で抽象化する。

```mermaid
flowchart LR
    AI["AI チャット (hap-ai)"]
    L1["第1層: プロバイダ内蔵 Web Search\n(Gemini / OpenAI / Anthropic・明示オプトイン時)"]
    L2["第2層: Rust ツール web_search / web_fetch\n(Tavily Search & Extract / Brave BYOK + reqwest HTML->MD)"]
    SEC["安全隔離レイヤー\n(DNS Rebinding対策 / SSRF防御 / サイズ上限 / Untrusted境界タグ)"]

    AI -->|オプトイン＆対応プロバイダ| L1
    AI -->|ツール呼出 / JSページはTavily Extract| L2
    L1 --> SEC
    L2 --> SEC
    SEC -->|引用URL付きコンテキスト| AI
```

### 3.1 既定値（明示オプトイン）と Function Calling 併用制約のフォールバック
1. **既定 OFF（明示オプトイン）**:
   - `AiSettings.web_search.enabled` および `enable_provider_native_search` の既定値は **`false`** とする（施主の意図せず敷地情報・会話断片が外部検索エンジンへ送信されるのを防止）。
   - **ローカル LLM（`ProviderKind::LocalLlm`）利用時はプロバイダ内蔵検索を強制無効化** する（オフライン／ローカル完結の期待を裏切らないため）。
2. **ツール併用制約へのフォールバック（Gemini 等の制約対策）**:
   - Gemini 等の一部プロバイダでは、ネイティブ `google_search` とカスタム Function Calling（`ask_user_questions` / `propose_design_brief` 等）の同時指定に API 制約がある。
   - 同時指定不可のプロバイダ・モデルでは、以下の決定論的フォールバックを用いる：
     1. Tavily / Brave キーが登録済みなら、通常の Function Calling と競合しない **Read-Only 関数ツール `web_search`** を優先使用する。
     2. 未登録かつネイティブ検索 ON で最新情報調査が必要と判断された場合（またはユーザー明示指示時）、**ツールなしの検索専用軽量ターン** で最新情報を要約＋引用 URL 抽出し、その結果を `<untrusted_web_content>` として通常ターンへ注入する。
   - Stage 3（Blueprint 厳格 JSON ツール呼出）およびレビュー AI（Read-Only）では Web 検索を常に自動 OFF とする。
3. **進捗表示は M1.5a-2 実装済みの `AiActivityItem` を流用**:
   - 検索・取得の実行状態・クエリ・ヒット件数を既存の **`AiActivityItem`（`kind: ToolCall`、`AiActivityGroup.tsx`）** で表示し、独自進捗 UI は作らない。

---

## 4. セキュリティ・安全装置設計（`in-app-ai-architecture.md` 準拠）

1. **多層 SSRF ＆ DNS Rebinding 防御（Rust 側強制）**:
   - **スキーム制限**: `https://` のみ許可（`http://`, `file://`, `ftp://`, `data:` 等はすべて拒否）。
   - **接続直前の実 IP 検証（DNS Rebinding 対策）**: URL 文字列チェックだけに依存せず、**カスタム DNS Resolver（`reqwest::dns::Resolve` 等）で解決後の実 IP アドレスを接続直前に全件検査** し、以下のいずれかに該当する場合は即座に接続拒否する：
     - Loopback (`127.0.0.0/8`, `::1`)
     - Private (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7`)
     - Link-Local / クラウドメタデータ (`169.254.0.0/16`, `fe80::/10`)
     - CGNAT (`100.64.0.0/10`)・Unspecified (`0.0.0.0/8`, `::`)・Multicast / Documentation 帯
     - **IPv4-mapped IPv6（`::ffff:0:0/96`）**: 内部 IPv4 へ正規化展開して上記禁止帯と照合。
   - **リダイレクト毎ホップ検証**: 自動リダイレクトを無効化（`redirect::Policy::none()`）して手動ループ（最大 3 ホップ）で毎ホップ `https://` ＋ DNS 解決 IP 再検証を強制する。
   - **リソース上限**: タイムアウト 10 秒、最大レスポンス 2 MB、LLM 投入テキスト上限 8,000 文字。
2. **プロンプトインジェクション隔離**: `<untrusted_web_content source_url="..."> ... </untrusted_web_content>` で隔離し、外部 Web テキストからの命令実行・ロック解除・無断上書きを禁止（既存のロック保護・承認フローは 100% バイパス不可）。
3. **透明性・引用表示 & プライバシー**: 既存 `AiSettingsModal.tsx` に「Web 検索を許可する（既定 OFF）」トグル＋任意の Tavily / Brave API キー登録枠（既存 Vault 暗号化保存）を追加。検索実行ターンではチャットメッセージ下部に参照元タイトル＆URL リスト（`citations: Vec<WebCitation>`）を表示。
4. **コスト・ループ制御**: 1 ターンあたりの `web_search` / `web_fetch` 呼び出し上限を最大 3 回に有界化。

---

## 5. テスト計画（Slice D）
- `T-WEB-01`: `web_fetch` が `localhost` / `127.0.0.1` / `::ffff:127.0.0.1` / `100.64.x.x` / `169.254.169.254` / `192.168.x.x` / `file://`、DNS Rebinding（外部ホスト名がプライベート IP に解決されるモック Resolver）、および禁止 IP への 302 リダイレクトをすべて確実に拒否する。
- `T-WEB-02`: モック HTTP サーバでの HTML テーブル抽出・`<untrusted_web_content>` 隔離・文字数上限トリミング。
- `T-WEB-03`: 取得本文内のインジェクション文言でロック保護・承認フローが突破されないこと。
- `T-WEB-04`: 既定 OFF（オプトイン）および `LocalLlm` 時の強制無効、ネイティブ検索×Function Calling 併用時のフォールバック、既存 `AiActivityItem` 記録・`citations` UI 表示確認。
