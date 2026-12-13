# 01. アプリ専用暗号化ストア・Cline式BYOK設定・VS Code準拠マルチセッションAIチャット設計

本書は、PR #9（`app/milestone1-brushup`）に続く**次期実装 PR（例: `app/ai-ux-and-security`）向けの詳細設計書**である（PR #9 では設計ドキュメントのみ先行収録し、実コード実装は次の PR で行う）。
前提となる不変条件は [AGENTS.md](../../AGENTS.md)、要件は [docs/draft.md](../../docs/draft.md)、AI安全境界は [in-app-ai-architecture.md](../in-app-ai-architecture.md) に従う。

---

## 1. 背景と現状のギャップ

| 領域 | 現状実装の問題点 | 目指す設計（他ソフト / VS Code / Cline 準拠） |
| :--- | :--- | :--- |
| **APIキー保管** | 個別の API キー値を OS 資格情報マネージャーに直接平文エントリとして登録しており、OS UI 上で各サービスキーがそのまま参照可能 | **VS Code (`SecretStorage`) / Electron (`safeStorage`) 方式**：キー群はアプリ専用の AEAD 暗号化ファイル（`secrets.vault`）に保存し、OS 資格情報ストアにはアプリ用マスター鍵 1 本のみを保管（任意パスフレーズ保護にも対応） |
| **AI提案の過剰停止** | `Step 2` 等で `OPEN-004`（狭い壁のドア開閉軌跡干渉等）が 1 本起きるだけで `Escalated` となり、作成済み 1F/2F 間取り全体が破棄される | `hap-validator` の厳格検査（`OPEN-004` / `t_a03`）は維持しつつ、`hap-ai` 側で「狭い壁での引き戸優先」「自動勝手反転・引き戸救済」「最終手段としての問題建具のみスキップ＋警告付き `WaitingForApproval` 提示」を実装 |
| **BYOK 設定 UX** | 「キーID手入力＋保存」と「プロファイルID・表示名・モデル名・URL の全手入力」が分断されており、Antigravity / OpenCode 等のプリセットも無い | **Cline 方式の統合フォーム**：プロバイダ選択（OpenAI / Anthropic / Gemini / OpenRouter / **Antigravity** / **OpenCode** / Local LLM / CLI）に応じて推奨モデル一覧・エンドポイントを自動補完＋動的モデル一覧取得（`/models`）＋キーID意識不要の単一保存導線 |
| **チャット内モデル選択** | 右ペイン上部に利用中モデル名が表示されるだけで、チャット画面からモデルを切り替えられない | **VS Code Model Picker 原則**：チャット入力欄下部に検索・切替可能な **モデルピッカー（コンボボックス）** と **Thinking Effort ピッカー** を配置し、会話中いつでも切替可能にする |
| **複数セッション並列実行** | `AppController` が単一 `AiOrchestrator` と単一 `ai_chat_history` しか持たず、セッション作成・切替・同時実行ができない（`AiBusy`） | **VS Code Chat Sessions 原則**：ヘッダにセッション履歴リスト／切替・`+ 新規チャット` を備え、Rust Core 側で複数 `AiSession` を独立管理してバックグラウンド同時実行を可能にする |

---

## 2. アプリ専用暗号化ストア設計（`hap-ai::vault`）

### 2.1 他ソフトウェアの標準方式（調査結果の整理）
- **VS Code (`SecretStorage`) / Electron (`safeStorage`)**: 個別の秘密情報自体はアプリ固有のローカルストア（SQLite や暗号化ファイル）へ保存し、その復号に使うマスター暗号鍵のみを OS 保護領域（Windows DPAPI / macOS Keychain / Linux Secret Service）で保護する。
- **重要なセキュリティ境界（事実整理）**:
  - Windows 環境では、同一ログインユーザー権限で起動された別プロセスに対して OS 仕様上 DPAPI の復号を完全遮断することはできない（VS Code / Electron も同仕様）。
  - しかし、個別の API キーを直接 Windows 資格情報マネージャーに並べる方式をやめ、**本ソフト専用の暗号化フォーマット（AAD バインド済み AEAD）で `ai-secrets.vault` へ閉じ込める** ことで、OS の汎用資格情報画面からの生キー露出・他ツールによる一覧参照を防ぐ。

### 2.2 `EncryptedVaultCredentialStore` 仕様
- **保存先**: アプリデータディレクトリ配下（例: `%APPDATA%/house-archi-pilot/ai-secrets.vault`、原子的 tmp+rename 保存）。
- **暗号方式・フォーマット**:
  - ワークスペース新規依存候補: `chacha20poly1305`（または `aes-gcm`）、`argon2`、`rand`（次期 PR 実装時に追加承認を取得）。
  - AAD 固定値: `"house-archi-pilot.ai-vault.v1"`。
  - 保存 JSON エンベロープ構造：
    ```json
    {
      "format_version": 1,
      "kdf_mode": "os_master_key | argon2id_passphrase",
      "salt_b64": "...",
      "nonce_b64": "...",
      "ciphertext_b64": "..."
    }
    ```
  - 復号後ペイロード: `{ "secrets": { "<key_id>": "<secret_value>" } }`（Rust メモリ内 `HashMap` のみに保持し、`Debug` 出力は `[REDACTED]`）。
- **マスター鍵管理（2段階）**:
  1. **標準モード（OS 保護マスター鍵）**: 初回生成した 32-byte ランダム鍵 1 本のみを `keyring` 経由で `service="house-archi-pilot"`, `user="vault-master-key"` に保存（個別 API キー名・値は OS 資格情報ストアに一切登録しない）。
  2. **高セキュリティモード（任意・アプリ独自パスフレーズ）**: ユーザーが「アプリ専用パスフレーズでロック」を有効化した場合は、`Argon2id` でパスフレーズからマスター鍵を導出し、OS 資格情報ストアにも鍵を残さない（未解除時は `VaultLocked` 状態を UI へ通知し、パスフレーズ入力ダイアログで解除）。
- **Linux フォールバック禁止**: 暗号鍵ストアが利用できない環境で平文ファイルへフォールバックせず、`VaultUnavailable` エラーを返す。
- **互換マイグレーション**: 初回起動時、旧バージョンで `ai-settings.json` の `registered_secret_keys` に紐づくエントリが OS 資格情報マネージャーにあれば、`ai-secrets.vault` へ自動取り込みする（移行完了後に旧エントリを削除可能とする）。

---

## 3. AI 提案停止（`Escalated`）の緩和設計（`hap-ai`）

`hap-validator` の決定論的整合性検査と既存テスト（`t_a03`, `t_v04`）を弱体化せず、**段階実行・プレビュー提示パイプライン側**で救済する。

1. **狭い壁への `OPEN-004` 予防（プロンプト強化）**:
   - `architectural_guide.md` に「壁長 1200mm 未満の狭い廊下壁では `hinged_door` の 2 本近接配置を避け、`sliding_door`（または廊下幅 1365mm 以上）を使用する」ルールを明記。
2. **ドア干渉（`OPEN-004`）の自動救済ステップ（`try_apply_incremental`）**:
   - リトライ後も `AddOpening`（ドア）のみが `OPEN-004` で残った場合、Rust 側の候補検証として `swing_side` 反転 → `swing_direction` 反転 → `SlidingDoor` 変換の順に `working_engine.dry_run` を試し、**検証を完全にパスする代替案が見つかれば採用**（`rationale` に調整内容を追記）。
3. **非構造ドアのグレースフル・スキップ**:
   - 構造・部屋・壁（`Step 1`, `Step 3`, `Step 4`）がすべて正常に確定済みであり、残失敗が **付加的な `AddOpening` のみ** に限定される場合、全案を `Escalated` で破棄せず、有効な全パッチを **`WaitingForApproval`（差分プレビュー）** として人間へ提示する（スキップされた建具ID・位置・理由を `rationale` と `ValidationReport` の `Warning` として明示し、人間が 2D キャンバス上で配置・承認できるようにする）。

---

## 4. Cline 式 BYOK プロバイダ設定 UI と対応プロバイダ拡充

### 4.1 `ProviderKind` とプリセット拡張（`hap-ai` / `types.ts`）
既存の `OpenAi`, `Anthropic`, `Gemini`, `OpenRouter`, `LocalLlm`, `Cli` に加え、設定体験上のファーストクラスプリセット／種別を追加・拡充する：

| プロバイダ表示名 | 内部種別 / 接続方式 | 既定エンドポイント・コマンド例 | 推奨モデル候補（プルダウン） |
| :--- | :--- | :--- | :--- |
| **OpenAI** | `open_ai` | `https://api.openai.com/v1` | `gpt-5`, `gpt-4.1`, `o4-mini`, `gpt-4o-mini` |
| **Anthropic (Claude)** | `anthropic` | `https://api.anthropic.com` | `claude-sonnet-4-5`, `claude-opus-4-5`, `claude-haiku-4-5` |
| **Google Gemini** | `gemini` | `https://generativelanguage.googleapis.com` | `gemini-2.5-pro`, `gemini-2.5-flash`, `gemini-4-hydrogen` |
| **OpenRouter** | `open_router` | `https://openrouter.ai/api/v1` | `openai/gpt-5`, `anthropic/claude-sonnet-4.5`, `google/gemini-2.5-pro` 等＋動的取得 |
| **Antigravity** | `antigravity`（公式 `agy` CLI ヘッドレス） | `agy`（`--input-format stream-json --output-format stream-json --sandbox`、APIキー不要・非公式プロキシ禁止） | `agy models` 動的取得 + `gemini-4-hydrogen-medium` 等 |
| **OpenCode** | `open_code`（`opencode` CLI / ローカルサーバー） | `opencode` またはローカルサーバー URL | ユーザー設定またはエンドポイント `/models` |
| **ローカルLLM (Ollama / LM Studio)** | `local_llm` | `http://localhost:11434/v1` / `1234/v1` | `/v1/models` / `/api/tags` 動的取得 |
| **ローカルCLI** | `cli` | `claude` / `codex` / `gemini` / `ollama` | プロファイルごと設定 |

※ Antigravity / OpenCode でローカルプロキシまたはローカル実行を使う場合も、`validate_local_endpoint` 等のセキュリティ境界（ループバック限定モード・HTTPS 強制）を維持する。

### 4.2 Cline 準拠の BYOK 画面設計（`AiSettingsModal.tsx`）
- **1フォーム統合（初心者向け）**:
  - 上部の「キーID手入力」を廃止し、ユーザーが選ぶのは **① プロバイダ種別（プルダウン） → ② APIキー（必要な場合） → ③ モデル名（プルダウン＋検索＋自由入力＋[一覧を取得]ボタン）** の 3 ステップのみ。
  - 裏側では `profile.id` に基づく `secret_ref.key_id` を自動生成して `secrets.vault` へ暗号化保存する（上級者向けに既存の登録済みプロファイル一覧・削除・詳細タイムアウト/リトライ設定も折りたたみで残す）。
- **Rust Core 動的モデル一覧取得コマンド**:
  - `fetch_provider_models(kind, endpoint_url, api_key_or_profile_id) -> Vec<String>` を `hap-ai` / `hap-app-api` / `hap-tauri` に追加（UI 層から直接 `fetch` せず Rust Core 集約ルールを遵守）。

---

## 5. VS Code Chat UI 原則準拠の刷新（Model Picker + 複数セッション並列実行）

### 5.1 Rust Core 側のマルチセッション管理（`hap-app-api` / `hap-model`）
現在 `AppController` にある単一の `ai: AiOrchestrator` と `ai_chat_history: Vec<AiChatMessageRecord>` をセッション集合へ移行する。

```rust
pub struct AiSessionRecord {
    pub session_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub profile_id: Option<String>, // セッションごとに使用モデルを記憶可能
    pub thinking_effort: ThinkingEffort,
    pub messages: Vec<AiChatMessageRecord>,
}
```
- **並列実行アーキテクチャ**:
  - `AppController` は `sessions: BTreeMap<String, AiSessionRuntime>`（各セッションが独立した `AiOrchestrator` と `pending_proposal` と `progress` を持つ）と `active_session_id: String` を管理する。
  - Tauri `submit_ai_prompt(session_id, prompt, profile_id, thinking_effort)` と `cancel_ai_prompt(session_id)` は **`session_id` 単位でキャンセル・進捗チャンネルを分離** する。
  - これにより「セッション A で 2 階建て間取りを生成中」の間に、ユーザーが `＋ 新しいチャット` でセッション B を開き、別モデルや別条件の間取り相談・試作を **完全に同時並列実行** できる。
  - **設計承認と楽観ロック（安全装置の維持）**: セッション A・B の両方が `WaitingForApproval` を返しても、先に承認された側が `document.revision` をインクリメントするため、もう一方は必ず `RevisionConflict` で安全に検知され、無自覚な上書きは一切起きない。
- **永続化後方互換（`.hap-savefile`）**:
  - `ProjectDocument` に `#[serde(default)] pub ai_sessions: Vec<AiSessionRecord>` を追加（既存の `ai_chat_history` がある旧ファイル読込時は自動的に初期セッション `"default"` へマイグレーション）。

### 5.2 フロントエンド VS Code Chat UI 構成（`AiChatPanel.tsx` / `ViewModel`）

```text
+--------------------------------------------------+
| AI チャット                         [+ 新規] [⚙] |  <-- View Header (VS Code準拠)
| [▾ セッション: 家族4人・2F建て案 (実行中 ⏳)  ] |  <-- Sessions Switcher / History List
+--------------------------------------------------+
| (アクティブセッションの会話スレッド)              |
|  - 質問カード (ページネーション + 自由入力)      |
|  - 思考過程ライブ表示 (Elapsed + Steps)          |
|  - インライン差分プレビュー (承認 / 却下)        |
+--------------------------------------------------+
| [入力欄 (自動伸長 textarea)                    ] |
| [▾ Gemini 2.5 Pro ▼] [▾ Medium ▼]      [送信/■]  |  <-- Input Footer: Model Picker + Effort
+--------------------------------------------------+
```

- **※1 モデルピッカー（チャット画面内コンボボックス）**:
  - 入力欄下部左端に、VS Code / Antigravity と同等の検索可能な **Model Picker コンボボックス／ドロップダウン** を配置。登録済みプロファイル＋モデル一覧からワンクリックで切替でき、末尾の `モデル・BYOK設定を管理...` から `AiSettingsModal` を開ける。
  - アクティブプロファイル切替時は `update_ai_settings`（またはセッション指定 `profile_id`）を即時反映。
- **※2 セッションリスト & 並列実行インジケータ**:
  - ヘッダの `[+ 新しいチャット]` で即座に新セッションを作成し、セッションスイッチャーで全セッションの **タイトル・状態バッジ（`思考中` / `承認待ち` / `停止` / `アイドル`）** を一覧・切替可能にする。
  - バックグラウンド実行中の他セッションがある場合は、`DomainEvent` 経由でタイトル横にスピナー／件数を表示し、完了や `承認待ち` になったら一覧からすぐ切り替えられる。

---

## 6. アーキテクチャ不変条件チェック（`design-doc-check`）

| 不変条件 | 適合確認 | 根拠 |
| :--- | :--- | :--- |
| **1. Core集約（Rust）** | 適合 | 暗号化ストア（`secrets.vault`）・モデル一覧取得（`fetch_provider_models`）・複数 `AiSession` オーケストレーション・ドア救済検証・保存マイグレーションすべてを `hap-ai` / `hap-model` / `hap-app-api` に配置 |
| **2. 薄いUI（Tauri）** | 適合 | `AiChatPanel.tsx` / `AiSettingsModal.tsx` は `ViewModel` と `UiCommand` / Tauri IPC 経由の表示・選択・入力転送のみを行い、業務・暗号化・検証ロジックを持たない |
| **3. 3D・プラグイン境界** | 適合 | `ProjectDocument` 単一モデル構造（`ai_sessions` 追加は `#[serde(default)]` 後方互換）を維持し、外部 3D / プラグイン境界に影響なし |
| **4. アプリ内AI安全装置** | 適合 | 並列セッション時も各提案は必ず `WaitingForApproval` で停止し、人間承認＋ロック保護＋`base_revision` 楽観ロック＋Rust 整合性チェックを通過 |
| **5. 企画草案（[draft.md](../../docs/draft.md)）整合** | 適合 | §2「VS Code / Antigravity Editor 等のモダンな AI エディタの UI 採用」「BYOK 方式」に直接合致 |

---

## 7. 次期実装 PR 向けフェーズ分割・IPC 契約・検証計画

### 7.1 実装フェーズ（次期ブランチ `app/ai-ux-and-security` 等で順次実装）

1. **Phase 18-A（暗号化ストア＋BYOK 基盤拡張）**:
   - `hap-ai` に `EncryptedVaultCredentialStore`、`Antigravity` / `OpenCode` プリセット、`fetch_provider_models` を実装。
   - 対象クレート: `Cargo.toml`, `crates/hap-ai/src/vault.rs` [NEW], `crates/hap-ai/src/settings.rs`, `crates/hap-ai/src/providers/`
2. **Phase 18-B（AI 提案停止緩和）**:
   - `hap-ai` に `OPEN-004` 自動勝手反転・引き戸変換救済と、非構造建具のみ失敗時の警告付きグレースフル・スキップを実装。
   - 対象ファイル: `crates/hap-ai/src/lib.rs`, `crates/hap-ai/src/architectural_guide.md`
3. **Phase 18-C（Rust マルチセッション並列実行＋保存互換）**:
   - `hap-model` / `hap-app-api` / `hap-tauri` に `AiSessionRecord`、セッション単位 `AiOrchestrator` プール、Tauri IPC を実装。
   - 新規・更新 Tauri IPC / `ViewModel`：
     - `create_ai_session(title?: Option<String>, profile_id?: Option<String>) -> TauriDispatchResponse`
     - `switch_ai_session(session_id: String) -> TauriDispatchResponse`
     - `delete_ai_session(session_id: String) -> TauriDispatchResponse`
     - `submit_ai_prompt(session_id: String, prompt: String, profile_id?: Option<String>, thinking_effort?: Option<ThinkingEffort>) -> TauriDispatchResponse`
     - `cancel_ai_prompt(session_id: String) -> bool`
     - `fetch_provider_models(kind: ProviderKind, endpoint_url?: Option<String>, profile_id?: Option<String>, api_key?: Option<String>) -> Vec<String>`
     - `set_vault_passphrase(passphrase: Option<String>)` / `unlock_secret_vault(passphrase: String)`
     - `DomainEvent` に `session_id` を含め、非アクティブセッションの進捗・完了・承認待ちもリアルタイム通知する。
4. **Phase 18-D（VS Code 準拠 UI ＋ Cline 式 BYOK UI）**:
   - `AiSettingsModal.tsx` のプロバイダ別フォーム＋動的モデルプルダウン化、`AiChatPanel.tsx` のモデルピッカーコンボボックス＆セッションスイッチャー／並列表示を実装。

### 7.2 自動テスト＆手動受入チェックリスト（次期 PR 完了ゲート）

| ID | 対象 | 検証内容 |
| :--- | :--- | :--- |
| `T-18-01` | `hap-ai` (`vault`) | `ai-secrets.vault` の AEAD 暗号化ラウンドトリップ、別ファイル/改ざん時の拒否、OS 保護マスター鍵と `Argon2id` パスフレーズモードの切替、旧 keyring キー移行 |
| `T-18-02` | `hap-ai` (`fetch_models`) | OpenAI互換 `/models` / Gemini `/v1beta/models` / Ollama `/api/tags` からのモック取得とエラー時シークレットマスク |
| `T-18-03` | `hap-ai` (`OPEN-004` 救済) | `OPEN-004` のみ残ったステップで勝手反転または引き戸変換による救済、`t_a03` / `t_v04` 非破壊確認 |
| `T-18-04` | `hap-app-api` / `hap-model` | 2セッション同時実行（Session A 生成中に Session B 完了）、`revision` 衝突時の楽観ロック拒否、旧 `.hap-savefile`（単一履歴）マイグレーション |
| `T-18-05` | `frontend` (`AiSettingsModal`) | プロバイダ選択による推奨モデル一覧・エンドポイント自動補完、`fetchProviderModels` 反映、キーID手入力不要保存 |
| `T-18-06` | `frontend` (`AiChatPanel`) | 入力欄下部コンボボックスからのモデル切替、`+ 新規チャット`・セッション一覧切替・バックグラウンド実行中バッジ表示 |
| `M-18-01` | 実機デスクトップ | Windows 資格情報マネージャーに個別サービス API キー平文エントリが増えず、`ai-secrets.vault` のみに暗号化保存されること |
| `M-18-02` | 実機デスクトップ | セッションAで間取り生成中にセッションBを開き、別条件の質問や別モデルへ切り替え並列実行できること |
