# 01: Windows CLI コンソールウィンドウ抑止 ＆ AI ツールエンベロープ解析修正 ＆ 診断レポート出力設計

- **ステータス**: 実装完了（PR #20・CI 全通過済み）
- **対象ブランチ / worktree**: `suppress_command_prompt_window`（`007_suppress_command_prompt_window`）
- **対象クレート**: `crates/hap-ai`, `crates/hap-app-api`, `crates/hap-tauri`（薄いコマンド橋渡し）, `frontend/`（薄いエクスポートボタン）
- **関連正本**:
  - [AGENTS.md](../../AGENTS.md)
  - [design-document/in-app-ai-architecture.md](../in-app-ai-architecture.md)
  - [design-document/004_milestone1-ai-ux-and-security/01-secret-vault-byok-and-vscode-chat-ux.md](../004_milestone1-ai-ux-and-security/01-secret-vault-byok-and-vscode-chat-ux.md)
  - [design-document/005_plan-milestone1-5-ai-floorplan-quality/03-three-stage-pipeline-and-blueprint-compiler.md](../005_plan-milestone1-5-ai-floorplan-quality/03-three-stage-pipeline-and-blueprint-compiler.md)

---

## 1. 背景と発生事象（事実の整理）

ユーザーによる実機検証（Windows リリースビルド `hap-tauri.exe` + Antigravity `agy` CLI / `gemini-helium-medium`）で、以下 2 件の不具合が確認された。

### 事象 1: AI 応答の `ask_user_questions` ツール JSON が生テキストとしてチャット欄にそのまま表示される
- **観測事実**:
  - AI チャット欄に `{"tool":"ask_user_questions","args":{"message":"...","questions":[...]}}` 形式の JSON 文字列がそのまま出力され、クリック式質問カード（`QuestionCardsWidget`）が表示されない。
  - ステータスは `アイドル`（`AiWorkflowState::Idle`）、アクティビティは `間取りを設計しました 16s` となっており、スキーマエラー再試行や `Escalated` には遷移していない。
- **コード上の根本原因（特定済み）**:
  1. **テキストエンベロープ解析の脆さと無音フォールバック**（`crates/hap-ai/src/providers/mod.rs:881-960` `parse_text_envelope_to_response`）:
     - `strip_markdown_json_fence(trimmed)` は**文字列全体**が先頭 ```` ```json ````/```` ``` ```` かつ末尾 ```` ``` ```` で囲まれている場合しか除去しない（大文字 ```` ```JSON ```` や前後の補足文付きフェンスに対応しない）。
     - 文字列全体に対して `serde_json::from_str::<Value>(clean)` のみを試行するため、JSON の末尾に補足文・余分な文字・複数 JSON オブジェクト・末尾カンマ・軽微な構文崩れ・途中打ち切りがあると**パース失敗**する。
     - また、`{"tool":"message","text":"{\"tool\":\"ask_user_questions\",...}"}` のような二重ラップ時にも内側のツール JSON を展開せず生文字列を返す。
     - パース失敗時、エラーを捨てて無条件に `LlmResponse { tool_calls: Vec::new(), assistant_message: Some(trimmed.to_string()), ... }` へフォールバックしている。
  2. **生ツール JSON 漏洩ガードとリトライの欠如**（`crates/hap-ai/src/lib.rs:2742-2773` `run_ai_agent`）:
     - `raw_patch_json` が空かつ `resp.assistant_message` が `Some` の場合、内容が未パースのツール JSON（`{"tool":"ask_user_questions",...}` 等）であっても通常の `assistant_reply` として即完了（`AiWorkflowState::Idle`）してしまう。
     - 結果として、既存の有界自動再試行ループ（`attempt < input.max_retries`）が発動せず、壊れた生 JSON がユーザー表示および次ターンの `conversation_history` に混入する。
  3. **単一ツールモード（Stage 2 / Stage 3 / Reviewer）での裸 JSON 非対応**（`crates/hap-ai/src/providers/mod.rs:881-960` / `crates/hap-ai/src/lib.rs:3870, 4123`）:
     - `parse_text_envelope_to_response` が `AiToolMode` を受け取らないため、CLI モードでモデルが `{"tool":...,"args":...}` を省略して引数 JSON 本体を直接返した場合、`propose_layout_patch` / `ask_user_questions` 以外のツール（`plan_architectural_zoning` / `compile_floorplan_blueprint` / `review_floorplan` 等）は空文字扱いとなり、原因不明の `EOF while parsing` エラーになる。
  4. **API プロバイダ側のテキストフォールバック偏り**（`gemini.rs:336`, `openai_compat.rs:347`, `anthropic.rs:306`）:
     - Function Calling を返さずテキストで JSON を返した際のフォールバックが `"patches"` のみ判定しており、`ask_user_questions` や `{"tool": ...}` エンベロープを救済できていない。

### 事象 2: AI 利用時・利用モデル一覧取得時にコマンドプロンプト画面が毎回ポップアップする
- **観測事実**:
  - Antigravity (`agy`) を使った AI 実行および設定画面からのモデル一覧取得のたびに、Windows のコマンドプロンプト（`conhost.exe`）ウィンドウが一瞬〜実行中ずっと表示される。
- **コード上の根本原因（特定済み）**:
  - リリースビルドの `hap-tauri.exe` は `#![cfg_attr(..., windows_subsystem = "windows")]`（`crates/hap-tauri/src/main.rs:1-4`）でコンソールを持たない GUI サブシステムとして動作する。
  - 一方、以下の本番サブプロセス起動箇所 3 件すべてで、Windows の `CREATE_NO_WINDOW`（`0x0800_0000`）フラグが設定されていないため、Windows が子コンソールプロセス（`agy.exe` 等）ごとに新規コンソールウィンドウを割り当てている。
    1. `crates/hap-ai/src/providers/agy.rs:175` — `fetch_agy_cli_models`（`agy models`）
    2. `crates/hap-ai/src/providers/agy.rs:280` — `AgyCliProvider::generate`（`agy --input-format stream-json ...`）
    3. `crates/hap-ai/src/providers/cli.rs:59` — `CliSubprocessProvider::generate`（`claude` / `codex` / `gemini` / `ollama` / `opencode` 等の CLI プロバイダ全般）

---

## 2. アーキテクチャ不変条件との整合性（`design-doc-check`）

| 不変条件 | 適合 | 根拠 |
| :--- | :---: | :--- |
| **Rust Core 集約** | 適合 | プロセス起動制御・エンベロープ抽出・Fail-Closed リトライ判定をすべて `crates/hap-ai` に集約する。 |
| **薄い Tauri UI** | 適合 | `frontend/` 側に JSON 修復・ツール判定・業務ロジックを追加しない。 |
| **3D ビューワー分離** | 適合 | 対象は `hap-ai` の CLI サブプロセスのみ。将来の 3D ビューワー（GUI 別プロセス）起動とは分離する。 |
| **プラグイン境界** | 適合 | プラグイン間通信やデータモデル破壊変更は発生しない。 |
| **アプリ内 AI 安全装置** | 適合 | 既存の Fail-Closed・有界再試行（最大 2 回）・秘密情報サニタイズ・人間承認フローを維持し、未パースツール JSON の Fail-Open 漏洩を塞ぐ。 |

- 基本設計（`design-document/core-architecture.md` / `design-document/in-app-ai-architecture.md`）との矛盾はなく、直下ファイルの改訂は不要。

---

## 3. 修正設計詳細

### 3.1 修正 A: Windows CLI コンソールウィンドウの完全抑止

#### 3.1.1 共通コマンドビルダーの導入
`crates/hap-ai/src/providers/cli.rs` に OS 差分を吸収する共通ヘルパー関数を追加する（外部クレート依存の追加なし）。

```rust
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// CLI サブプロセス用 `tokio::process::Command` を構築する。
/// Windows の GUI サブシステム（`windows_subsystem = "windows"`）から起動した際に
/// コンソールウィンドウが表示されないよう `CREATE_NO_WINDOW` を付与する。
#[cfg(windows)]
pub(crate) fn build_hidden_cli_command(program: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(windows))]
pub(crate) fn build_hidden_cli_command(program: &str) -> tokio::process::Command {
    tokio::process::Command::new(program)
}
```

#### 3.1.2 適用対象（全 3 箇所）
1. `crates/hap-ai/src/providers/agy.rs` — `fetch_agy_cli_models`: `Command::new(cli_command)` → `build_hidden_cli_command(cli_command)`
2. `crates/hap-ai/src/providers/agy.rs` — `AgyCliProvider::generate`: `Command::new(&self.cli_command)` → `build_hidden_cli_command(&self.cli_command)`
3. `crates/hap-ai/src/providers/cli.rs` — `CliSubprocessProvider::generate`: `Command::new(&self.cli_command)` → `build_hidden_cli_command(&self.cli_command)`

#### 3.1.3 付随リスクと確認事項（Windows 固有）
- `agy.exe` が内部で共有ローカルサーバー（`agy server`）や孫プロセスを起動する場合、親に `CREATE_NO_WINDOW` が付いていても孫側が明示的に `CREATE_NEW_CONSOLE` を指定するとウィンドウが出る可能性がある。
  - **実機確認**: `CREATE_NO_WINDOW` 適用後のリリースビルド `hap-tauri.exe` で、初回起動時（`agy server` 未起動状態）および連続呼び出し時にウィンドウが一切出ないか確認する。もし `agy server` 自動起動時のみウィンドウが出る場合は、`--no-server` の是非（レイテンシ影響あり）を人間判断とする。
- `agy` 実行時のカレントディレクトリが `house-archi-pilot` リポジトリ配下の場合、ワークスペース設定や指示ファイルを誤読するリスクを避けるため、必要に応じ `agy` 起動時の `.current_dir(std::env::temp_dir())`（または専用空ディレクトリ）設定も検討対象とする（第 5 章のデバッグ結果で確定）。

---

### 3.2 修正 B: AI テキストエンベロープ解析の堅牢化 ＆ 生 JSON 漏洩の Fail-Closed 防止

### 3.2.1 `LlmResponse` 契約（後方互換・スキーマ非破壊）
既存の `LlmResponse` / `AiRunTrace` 構造体フィールド（および `.hap-savefile` スキーマ）は破壊変更せず後方互換を完全に維持する。
- エンベロープ解析失敗を内部通知するための専用ツール名定数 `pub const INVALID_TOOL_ENVELOPE_MARKER: &str = "__invalid_tool_envelope__";` を導入し、解析不能なツール JSON 意図テキストを検知した場合は `LlmToolCall { name: INVALID_TOOL_ENVELOPE_MARKER, arguments_json: {"error": ..., "excerpt": ...} }` + `assistant_message: None` を返す。
- テキストエンベロープ解析関数を `parse_text_envelope_to_response_with_mode(response_text: &str, token_usage: TokenUsage, tool_mode: Option<AiToolMode>) -> LlmResponse` として拡張し、既存の `parse_text_envelope_to_response` は `tool_mode: None` のラッパーとして後方互換を維持する。

#### 3.2.2 段階的 JSON 抽出パイプライン（決定論的・安全第一）
`parse_text_envelope_to_response_with_mode` では、以下の優先順で JSON 抽出を試みる。

1. **Markdown フェンス抽出の改善**:
   - 従来の先頭/末尾完全一致に加え、テキスト内に ```` ```json ... ``` ````（大文字小文字無視）または ```` ``` ... ``` ```` ブロックが含まれる場合、その内側を候補として抽出する。
2. **厳密 JSON パース（全体）**:
   - `serde_json::from_str::<Value>(candidate)` が成功すれば採用。
3. **ストリーミング先頭オブジェクト抽出（前後テキスト・複数 JSON 対策）**:
   - 文字列内の最初の `{` 位置から `serde_json::Deserializer::from_str(&slice).into_iter::<Value>()` で先頭の妥当な JSON オブジェクトを 1 つ抽出する。
   - これにより、`{"tool":"ask_user_questions",...}\n上記から選んでください。` のような**末尾補足文付き**や、前置きテキスト付き出力を安全に救済できる。
   - ※ 安全のため、抽出された JSON オブジェクトが既知のエンベロープ／ツール構造（`"tool"`, `"patches"`, `"questions"`, または `tool_mode` に対応した必須キー）を持つ場合のみツール呼び出しとして採用し、通常の会話文中に偶然含まれた `{...}` を誤爆させない。
4. **軽微な構文誤差（末尾カンマ等）の限定正規化**:
   - 文字列リテラル外での末尾カンマ（`,}` / `,]`）除去のみに限定した安全なリトライパースを行う（データ改ざんを防ぐため、途切れた JSON の推測補完や恣意的な値書き換えは行わない）。
5. **二重ラップの 1 段展開**:
   - `{"tool":"message","text":"{\"tool\":\"ask_user_questions\",...}"}` のように `tool == "message"` の `text` 自体がツールエンベロープ JSON である場合、最大 1 回だけ再解析して本来のツール呼び出しへ正規化する（無限再帰防止のため深さ上限 1）。
6. **単一ツールモード時の裸 JSON 救済**:
   - `tool_mode` が単一ツール専用（`Stage2Zoning` / `Stage3Blueprint` / `ReviewerReadOnly` / `IncrementalPatchOnly`）で、モデルが `{"tool":...,"args":...}` を省略して引数オブジェクト本体を返した場合、そのモードの唯一許可ツールとして `LlmToolCall` にラップする。
   - `DesignRouter` 時も、`"patches"` / `"questions"` に加えて `"desired_rooms"` + `"target_floors"`（`calculate_area_budget`）や `"priority_ranking"`（`propose_design_brief`）等の曖昧でないトップレベルキーを必要に応じて判別可能にする。
7. **ツールエンベロープ失敗検知（Fail-Closed マーキング）**:
   - 上記 1〜6 いずれも成功しなかったが、生テキストがツール呼び出し JSON の意図を示す特徴（例: `strip` 後に `{` で始まり `"tool"` キーまたは既知ツール名 `"ask_user_questions"` / `"calculate_area_budget"` / `"propose_layout_patch"` / `"propose_design_brief"` / `"propose_circulation_preferences"` / `"plan_architectural_zoning"` / `"compile_floorplan_blueprint"` / `"review_floorplan"` を含む）を持つ場合:
     - `LlmToolCall { name: INVALID_TOOL_ENVELOPE_MARKER, arguments_json: {"error": ..., "excerpt": ...} }` を設定する。
     - `assistant_message` は `None` とし、生 JSON を通常テキストとして流さない。

#### 3.2.3 `run_ai_agent` での生 JSON 漏洩ガード ＆ 有界リトライ
`crates/hap-ai/src/lib.rs` の `run_ai_agent`（および Stage 2 / Stage 3 の呼び出し箇所）で以下を追加する。

- `normalize_response_envelope` による防御的再解析のうえで `INVALID_TOOL_ENVELOPE_MARKER` を検知した場合:
  - 通常の `assistant_reply` として返却することを**禁止**する。
  - `attempt < input.max_retries`（最大 2 回）の範囲で `AiActivityKind::Retry` を記録し、具体的な失敗理由（例: `Your previous response looked like a tool JSON envelope but could not be parsed as valid JSON ({parse_err}). Return ONE complete, syntactically valid JSON object matching {"tool":"<tool_name>","args":{...}} with no markdown fences, no trailing prose, and no truncation.`）を `feedback` に詰めて再試行する。
  - リトライ上限到達時は `AiWorkflowState::Escalated`（`stop_reason: "invalid_tool_envelope"`）へ遷移させ、壊れた生 JSON がチャット履歴や次ターンコンテキストを汚染しないようにする。
- なお、`ask_user_questions` の質問数が多すぎて出力トークン上限で途切れるケースを防ぐため、システムプロンプトおよび `agy` プロンプトで「質問は簡潔に（原則 3〜5 問・各選択肢 2〜4 個程度）、完全な 1 つの JSON オブジェクトで出力する」ガイドを補強する。

#### 3.2.4 他プロバイダとの一貫性
- `gemini.rs` / `openai_compat.rs` / `anthropic.rs` で Function Calling が返らずテキストのみ返った場合、テキストが `{` または ```` ```json ```` で始まるツール JSON であれば共通の `parse_text_envelope_to_response_with_mode` を経由させる（通常の日本語会話テキストには一切干渉しない）。

#### 3.2.5 検討・検証事項（`agy --json-schema` について）
- `agy --help` には `--json-schema` オプションが存在する。ただし、`DesignRouter` は 5〜7 種類のツールを切り替えるため、複雑な `oneOf` スキーマを渡すと一部モデルで拒否・不安定化する恐れがある。
- したがって本修正では、まず **3.2.2 + 3.2.3 の Rust 側決定論パーサ＆Fail-Closed ガード**を必須実装とし、`--json-schema`（軽量エンベロープスキーマまたは単一ツールステージ限定適用）は実機検証結果を見て別判断とする。

#### 3.2.6 付随バグ確認（軽微・同時修正）
- `crates/hap-ai/src/providers/mod.rs:1124`: `fetch_provider_models` で `ProviderKind::Antigravity` 時に `"agy"` が固定指定されている。既存シグネチャの後方互換を維持しつつ `cli_command` 未指定時は `"agy"` を使う。

---

### 3.3 修正 C: サニタイズ済み診断レポート出力機能（バグ報告用 JSON エクスポート＆コピー）

不具合再現時にユーザーが 1 クリックで安全な診断データを提出できるよう、Rust Core 主導の診断レポート出力機構を追加する。

#### 3.3.1 Rust Core 側の設計（`crates/hap-app-api`）
- **直近実行履歴のリングバッファ保持**:
  - `AppController` に `recent_ai_runs: VecDeque<AiDiagnosticRunRecord>`（上限 20 件）を追加し、`finish_ai_prompt_detached` / `finish_ai_review_detached` 完了時に自動記録する。
  - `AiDiagnosticRunRecord` は以下を保持する（すべて `sanitize_secrets` 済み）:
    - `recorded_at: String`
    - `session_id: String`
    - `outcome_state: String`（`idle` / `waiting_for_approval` / `escalated` / `cancelled` / `review`）
    - `trace: AiRunTrace`（`run_id`, `provider_id`, `model_name`, `stop_reason`, `tool_calls`, `retry_count`, `token_usage`, `latency_ms`, `validation_reports`）
    - `activities: Vec<AiActivityItem>`（思考時間・リトライ理由・エンベロープ解析エラー抜粋等）
    - `escalation_reason: Option<String>`
    - `escalation_diagnostics: Vec<String>`
- **診断バンドル生成・書き出し API**:
  - `DiagnosticReportBundle`（`report_schema_version = 1`）を `AppController::build_diagnostic_report(&self)` で生成:
    - `exported_at`, `app_version`, `os`, `arch`
    - `project_summary`（`project_name`, `revision`, `floor_count`, `room_count`, `wall_count`, `opening_count`, `stair_count`）
    - `active_session_id`, `ai_state`
    - `ai_profiles_summary`: 各プロファイルの非機密メタ情報のみ（`id`, `kind`, `display_name`, `model_name`, `cli_command`, `timeout_secs`, `has_secret_ref` — **API キーや資格情報文字列は絶対に格納しない**）
    - `validation_report`: 現在の整合性診断レポート
    - `active_session_messages`: アクティブセッションのチャット履歴（`sanitize_secrets` 済み）
    - `recent_ai_runs`: 直近最大 20 件の `AiDiagnosticRunRecord`
  - `AppController::build_diagnostic_report_json(&self) -> Result<String, AppApiError>`:
    - JSON シリアライズ後に `credential_store.all_secret_values()` を使って文字列全体へ二段目の `sanitize_secrets` を適用（Defense-in-Depth）。
  - `AppController::export_diagnostic_report(&self, path: &Path) -> Result<PathBuf, AppApiError>`:
    - `.json` 拡張子を保証し、UTF-8（BOM なし）で書き出す。

#### 3.3.2 薄い Tauri ブリッジ（`crates/hap-tauri/src/gui.rs`）
- `pick_diagnostic_export_file(app, default_name)`: `.json` フィルタ付きのファイル保存ダイアログ。
- `export_diagnostic_report(state, path)`: `AppController::export_diagnostic_report` を呼び出してファイル保存。
- `get_diagnostic_report_json(state)`: クリップボードコピー用のサニタイズ済み JSON 文字列を返す。

#### 3.3.3 薄い UI（`frontend/src/layout/BottomPanel.tsx`・`App.tsx`・`api/client.ts`）
- 下部パネル「AIトレース」タブ内に以下 2 ボタンを配置（業務ロジック・サニタイズ処理は一切持たない）:
  - `診断ログを保存 (.json)` → ダイアログで保存先選択 → `export_diagnostic_report` 呼び出し → ステータスバー通知
  - `診断JSONをコピー` → `get_diagnostic_report_json` 呼び出し → `navigator.clipboard.writeText` でコピー → ステータスバー通知
- トレース実行前でも（設定・環境・チャット履歴を含めて）出力可能にする。

---

## 4. テスト計画

### 4.1 決定論的ユニット／結合テスト（`crates/hap-ai` / `crates/hap-app-api` / `frontend`）
1. **エンベロープ解析テスト**（`parse_text_envelope_to_response_with_mode`）:
   - 正常な `{"tool":"ask_user_questions","args":{...}}` → `tool_calls` + `raw_questions_json` に正規化。
   - 前後に日本語補足文がある `{"tool":"ask_user_questions",...}\nご確認ください。` → 正常に抽出。
   - 前後にテキストを含む ```` ```json ... ``` ```` / ```` ```JSON ... ``` ```` ブロック → 正常に抽出。
   - 末尾カンマ（`,}` / `,]`）を含む JSON → 正常に救済。
   - 二重ラップ `{"tool":"message","text":"{\"tool\":\"ask_user_questions\",...}"}` → 展開して `ask_user_questions` として認識。
   - 途中打ち切り（閉じ括弧欠損）の `{"tool":"ask_user_questions","args":{"message":"...` → `assistant_message` へ漏洩させず `INVALID_TOOL_ENVELOPE_MARKER` を返す。
   - 通常の日本語テキスト（文中に `{1F}` 等の波括弧を含む）→ 誤検知せず `assistant_message` として返す。
   - 単一ツールモード（`Stage2Zoning` / `Stage3Blueprint` / `ReviewerReadOnly`）での裸 JSON 救済。
2. **エージェントリトライ＆Fail-Closed テスト**（`run_ai_agent`）:
   - 1 回目に途中切れ `{"tool":"ask_user_questions",...` を返し、2 回目に正常 JSON を返すモックプロバイダ → 自動リトライで質問カード `questions` が返る（生 JSON は漏洩しない）。
   - 全試行で壊れたツール JSON を返すモックプロバイダ → `AiWorkflowState::Escalated`（`stop_reason == "invalid_tool_envelope"`）になり、`assistant_message` が `None` である。
3. **CLI サブプロセス回帰テスト**（`crates/hap-ai/tests/phase18_tests.rs` / `phase9_tests.rs`）:
   - `build_hidden_cli_command` 経由で `fetch_agy_cli_models` / `AgyCliProvider::generate` / `CliSubprocessProvider::generate` が Windows / 非 Windows で従来通り stdin/stdout/stderr パイプ通信・タイムアウト・強制終了できること。
4. **診断レポート出力＆秘密情報サニタイズテスト**（`crates/hap-app-api`）:
   - `build_diagnostic_report_json` / `export_diagnostic_report` で直近 AI 実行履歴・チャット履歴・プロファイル要約が出力されること。
   - Vault に登録した秘密情報（API キー）がチャットやエラー文面に混入していても、出力 JSON に**一切含まれず** `[REDACTED]` に置換されること。
5. **フロントエンドテスト**（`frontend`）:
   - `BottomPanel` の「AIトレース」タブで `診断ログを保存 (.json)` / `診断JSONをコピー` が表示され、コールバックが呼ばれること。

### 4.2 人間側実機検証チェックリスト（Windows リリースビルド）
- [ ] `hap-tauri.exe` 起動後、設定画面で Antigravity（`agy`）の「モデル一覧取得」を押下してもコマンドプロンプトが表示されない。
- [ ] AI チャット送信（`agy`）および初回起動時（`agy server` 未起動状態）でもコマンドプロンプトが表示されない。
- [ ] 「家族4人の間取りを提案してください。そのほかはヒアリングをしてください。」等で質問カード UI（選択肢クリック）が正常に表示され、生 JSON が表示されない。
- [ ] 下部パネル「AIトレース」タブの `診断ログを保存 (.json)` で `.json` が出力され、API キー等の秘密情報が含まれていないこと。

---

## 5. 実装フェーズ分割（完了）

1. **Phase 1**: `crates/hap-ai/src/providers/cli.rs`・`agy.rs` へ `build_hidden_cli_command`（`CREATE_NO_WINDOW`、非 Windows は `#[cfg(not(windows))]` 分離）導入。
2. **Phase 2**: `crates/hap-ai/src/providers/mod.rs`・`agy.rs`・`cli.rs`・各 API プロバイダのエンベロープ抽出堅牢化と `INVALID_TOOL_ENVELOPE_MARKER` 導入。
3. **Phase 3**: `crates/hap-ai/src/lib.rs`（`run_ai_agent` / Stage 2 / Stage 3）への生 JSON 漏洩ガード＋有界リトライ導入。
4. **Phase 4**: `crates/hap-app-api`・`crates/hap-tauri`・`frontend/` へのサニタイズ済み診断レポート出力機能（保存＋コピー）追加。
5. **Phase 5**: Rust・Frontend テスト追加および決定論的検証（`cargo test` / `cargo clippy` / `cargo fmt` / `vitest` / `tsc` / `eslint` / `vite build` / GitHub Actions CI 全通過）。

---

## 6. 実装後の実機デバッグ知見と次フェーズ（008）への引き継ぎ

- **デバッグ用ファイル運用**: ローカル再現データ（`.hap-savefile`・診断レポート JSON 等）を誤コミットしないよう、リポジトリルートに `bug-report/` を `.gitignore` 除外ディレクトリとして設ける運用を採用した。
- **実機セーブファイル（`bug-report/Untitled Project.hap-savefile`）から判明した次課題**:
  - ヒアリング 6 問の質問カード生成および Stage 1（面積バジェット）・Stage 2（ゾーニング）は 0 エラーで通過した。
  - 一方、Stage 3（Blueprint コンパイル）では、1 回目（111 秒）でほぼ完成した 2 階建て間取りが生成されていたにもかかわらず、ソフト品質ルール `[PLAN-002]`（2F 廊下比率 `22.8% > 20%`、わずか 2 マス超過）がハード `Error` 扱いだったため全棄却され、2 回目の再生成で階段（`STAIR-002` / `STRUCT-003`）を破損、3 回目で元に戻り、計 202 秒待機した挙句に白紙（`rev=0`）のまま `Escalated` 終了する問題が確認された。
- **次フェーズへの引き継ぎ**:
  - 「ハード制約とソフト品質の分離・最良ドラフト救済」「一発再生成から局所修正への転換（`DraftToolEngine`）」「MCP サーバー（`hap-mcp`）経由のネイティブツール設計」は、次期設計 `design-document/008_plan-mcp-and-draft-tool-engine/`（設計ブランチ `plan/mcp-and-draft-tool-engine`）にて策定する。
