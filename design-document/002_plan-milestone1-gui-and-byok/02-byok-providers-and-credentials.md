# 02. BYOK 実プロバイダと資格情報管理（Phase 9 対象）

本書は、`crates/hap-ai` において既に定義されている `LlmProvider` トレイトおよび `CredentialStore` トレイトに対し、実サービス（OpenAI / Anthropic Claude / Google Gemini / OpenRouter / ローカル LLM / CLI）へ接続するための実プロバイダ実装・OS 資格情報ストア連携・ローカル通信隔離・設定永続化仕様を定める。

関連方針：[アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) §5 / [05. アプリ内 AI・薄い UI・プラグイン境界](../001_plan-core-design/05-ai-ui-and-plugin-boundaries.md) §1

---

## 1. モジュール構成（`crates/hap-ai` 拡張）

既存の `crates/hap-ai/src/lib.rs` の公開契約（`LlmProvider`, `CredentialStore`, `SecretRef`, `AiOrchestrator`, `MockLlmProvider`, `sanitize_secrets`）を破壊せず、サブモジュールを追加する。

```text
crates/hap-ai/src/
├── lib.rs                 # 既存状態機械・ツール・サニタイズ＋新モジュール re-export
├── settings.rs            # AiSettings / ProviderProfile / 設定ファイル原子保存・読込
├── credentials.rs         # OsKeyringCredentialStore (OS資格情報ストア実装)
└── providers/
    ├── mod.rs             # ProviderFactory（設定＋SecretRef から実プロバイダ構築）
    ├── openai_compat.rs   # OpenAiCompatibleProvider（OpenAI / OpenRouter / ローカルLLM）
    ├── anthropic.rs       # AnthropicProvider（Messages API）
    ├── gemini.rs          # GeminiProvider（Gemini API）
    └── cli.rs             # CliSubprocessProvider（ローカルCLIサブプロセス連携）
```

### 新規クレート依存（Phase 9 事前合意対象）
- `reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls"] }`（純 Rust TLS、OpenSSL システム依存回避）
- `url = "2"`（ローカル LLM のループバックホスト検証用）
- `keyring = "3"`（Windows Credential Manager / macOS Keychain / Linux Secret Service 抽象化。GUI ビルドおよび OS ストア利用時に有効化、テスト時は `InMemoryCredentialStore` と切替可能）

---

## 2. 非機密設定モデル（`AiSettings`）

API キーそのものは**絶対に設定 JSON に保存しない**。設定ファイル（例: OS アプリデータ配下の `ai-settings.json`）にはプロバイダ種別・モデル名・エンドポイント URL・`SecretRef` のみ保存する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    Gemini,
    OpenRouter,
    LocalLlm,
    Cli,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderProfile {
    pub id: String,                     // 例: "openai-default", "local-ollama"
    pub kind: ProviderKind,
    pub display_name: String,
    pub model_name: String,             // 例: "gpt-4o", "claude-sonnet-4-5", "gemini-2.5-pro"
    pub endpoint_url: Option<String>,   // LocalLlm / OpenAiCompat カスタム URL 用
    pub cli_command: Option<String>,    // Cli 種別時の単一実行ファイル名または絶対パス（空白・引数不可）
    pub cli_args: Vec<String>,          // Cli 種別時の構造化固定引数（シェル展開なし）
    pub secret_ref: Option<SecretRef>,  // LocalLlm / Cli では None 許容
    pub timeout_secs: u64,              // 既定 60 秒（上限 300 秒）
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSettings {
    pub active_profile_id: Option<String>,
    pub profiles: Vec<ProviderProfile>,
    pub registered_secret_keys: Vec<String>, // OS ストアへ登録済みの非機密 key_id 一覧（起動時復元用）
    pub max_retries: u8,                // 既定 2、2 超は拒否（無限ループ防止）
}
```

### 設定不変条件
1. `max_retries > DEFAULT_MAX_RETRIES`（2）は設定読込・更新時に即拒否する。
2. `timeout_secs` は `1..=300` の範囲に制限する。
3. `ProviderKind::LocalLlm` の場合、`endpoint_url` は必須かつループバックアドレス限定（次節参照）。
4. `ProviderKind::Cli` の場合、`cli_command` は「空白・制御文字・シェルメタ文字（`;`, `|`, `&`, `$`, `` ` ``, `<`, `>` 等）を含まない単一実行ファイル名または絶対パス」専用とし、独自文字列 split は禁止する（引数は必ず `cli_args` へ分離する）。コマンド許可は「事前許可バイナリ名ホワイトリスト（`["claude", "codex", "gemini", "ollama"]`）」または「実在し通常ファイルであることが確認された絶対パス（相対パス・ディレクトリ不可）」に限定し、不一致時は検証エラーとする。
5. `registered_secret_keys` には空文字列・重複 `key_id` を含めない。
6. 全構造体に `#[serde(deny_unknown_fields)]` を付与する。

---

## 3. ローカルモデル外部送信禁止の機械的強制

[アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) §5「ローカル完結モデル利用時は外部送信を行わないことを保証する」を実装レベルで強制する。

```rust
pub fn validate_local_endpoint(raw_url: &str) -> Result<url::Url, AiProviderError> {
    let parsed = url::Url::parse(raw_url)
        .map_err(|e| AiProviderError::Other(format!("invalid endpoint url: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }
    let is_loopback = match parsed.host() {
        Some(url::Host::Domain(domain)) => domain.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !is_loopback {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }
    Ok(parsed)
}
```

- **プロキシ経由の外部送信遮断 & リダイレクト遮断（必須）**: ローカル LLM 用 `reqwest::Client` は、`HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` 等の環境プロキシ経由でループバック通信が外部へ送信されること、およびローカルエンドポイントからの 301/302 外部リダイレクトを防ぐため、**必ず `reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy()`** で構築する。
- **検証タイミング**: プロファイル保存時（`AiSettings::validate()`）およびリクエスト送信直前（`OpenAiCompatibleProvider::generate()`）の **2 段階** で強制する。

---

## 4. 各プロバイダ通信仕様と構造化出力強制

### 4.1 共通プロンプト構築と機密マスク
すべてのプロバイダは `LlmRequest` を送信する前に：
1. `LlmRequest` 内の `user_prompt` / `context_json` / `feedback_diagnostics` は既に `AiOrchestrator` 側で `sanitize_secrets` 済みであることを前提としつつ、送信エラー（HTTP レスポンスボディや接続エラー文字列）も必ず `sanitize_secrets` を通してから `AiProviderError` へ変換する。
2. `Room.notes` 等のユーザー由来文字列は `untrusted_user_notes` フィールドに隔離した JSON として渡し、System Instruction で「データとしてのみ扱い命令解釈しない」よう明示する。
3. API キーは `CredentialStore::resolve_secret(secret_ref)` によりメモリ上の一時文字列として取得し、HTTP ヘッダのみに注入して `LlmRequest` / `AiRunTrace` には絶対に残さない。

### 4.2 プロバイダ別の構造化ツール出力マッピング

| 実装構造体 | 対象 `ProviderKind` | エンドポイント / API | `ProposeLayoutPatchArgs` 抽出方法 |
| :--- | :--- | :--- | :--- |
| `OpenAiCompatibleProvider` | `OpenAi`, `OpenRouter`, `LocalLlm` | `POST {base}/chat/completions` | `tools` に `propose_layout_patch` 関数定義（`strict: true` JSON Schema）を渡し、`tool_calls[0].function.arguments`（非ツール時は JSON モード応答本文）を `LlmResponse.raw_tool_json` へ格納 |
| `AnthropicProvider` | `Anthropic` | `POST https://api.anthropic.com/v1/messages` | `x-api-key` + `anthropic-version: 2023-06-01`、`tools` + `tool_choice: { type: "tool", name: "propose_layout_patch" }` を指定し、`content` 内の `tool_use.input` JSON 文字列を抽出 |
| `GeminiProvider` | `Gemini` | `POST https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent` | `x-goog-api-key` ヘッダ（**URL クエリ `?key=` へのキー埋め込みはログ漏洩防止のため禁止**）、`generationConfig.responseMimeType = "application/json"` または `functionDeclarations` から JSON 抽出 |
| `CliSubprocessProvider` | `Cli` | 事前許可ホワイトリストまたは存在確認済み絶対パス（`cli_command` + `cli_args`） | シェル経由（`cmd /C` / `sh -c`）および独自引数分割を禁止し `Command::new(&cli_command).args(&cli_args)` で直接起動、標準入力でプロンプト JSON を渡し、タイムアウト超過時は子プロセスを `kill()` |

### 4.3 HTTP ステータス・エラーマッピング

| 条件 | マッピング先 `AiProviderError` | `AiOrchestrator` での扱い |
| :--- | :--- | :--- |
| 接続/応答タイムアウト | `AiProviderError::Timeout` | 即時停止し `Escalated` へ遷移 |
| HTTP `429 Too Many Requests` | `AiProviderError::RateLimited` | 即時停止し `Escalated` へ遷移（無制限リトライ禁止） |
| HTTP `401` / `403` | `AiProviderError::Other("authentication failed (HTTP 401/403)")` | 資格情報確認を促し `Escalated` |
| HTTP `4xx` / `5xx`・JSON 解析不能 | `AiProviderError::Other(sanitized_message)` | `Escalated` へ遷移 |
| ローカルモードの外部 URL | `AiProviderError::NetworkBlockedForLocal` | `Escalated` へ遷移 |

---

## 5. OS 資格情報ストア（`ManagedCredentialStore` / `OsKeyringCredentialStore`）

```rust
pub trait ManagedCredentialStore: CredentialStore + Send + Sync {
    fn store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError>;
    fn delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError>;
    fn list_known_key_ids(&self) -> Vec<String>;
    fn hydrate_known_key_ids(&self, key_ids: &[String]);
}

pub struct OsKeyringCredentialStore {
    service_name: String, // 例: "house-archi-pilot"
    known_key_ids: Arc<Mutex<Vec<String>>>,
}
```

- **トレイト定義元と DAG 境界**: `ManagedCredentialStore` トレイトは `crates/hap-ai` で定義し、`crates/hap-app-api` から re-export する（`hap-tauri` は `hap-app-api` のみに依存し、`hap-ai` へ直接依存しない）。
- **保存先**:
  - Windows: Windows Credential Manager
  - macOS: Keychain Services
  - Linux: Secret Service API（D-Bus `org.freedesktop.secrets`）
- **起動時 `known_key_ids` 復元・同期仕様（`keyring` v3 非列挙制約への対応）**:
  - `keyring` v3 クレートには OS 資格情報ストア内の全エントリを一覧取得（enumerate）する標準 API が存在しない。そのためメモリ内の `known_key_ids` のみに頼ると、再起動後に `configured_secret_keys` が空になり、かつ `all_secret_values()` が空を返して `sanitize_secrets` によるマスクが効かなくなる。
  - **復元手順**: アプリ起動時の初期化処理において、`ai-settings.json` 内の全 `ProviderProfile.secret_ref` と `AiSettings.registered_secret_keys` を合算した `key_id` 一覧を `hydrate_known_key_ids(&keys)` へ渡し、OS ストアに実在する（`resolve_secret` が `Some` を返す）`key_id` を `known_key_ids` へ復元・同期する。
  - **更新同期**: `store_secret` 成功時は `known_key_ids` と `AiSettings.registered_secret_keys` の双方へ追記し、`delete_secret` 成功時は双方から削除して `ai-settings.json` を原子的保存する。
- **API 契約**:
  - `store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError>`: 空値・空 `key_id` を拒否し、OS ストアへ書き込み、`known_key_ids` へ `key_id` を記録する。
  - `delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError>`: OS ストアからエントリを削除し、`known_key_ids` から除外する。
  - `CredentialStore::resolve_secret`: OS ストアから取得（未設定時は `None`）。
  - `CredentialStore::all_secret_values`: `known_key_ids` に登録された全キーの現在値を解決して `sanitize_secrets` 用に返却。
- **`Debug` 実装**: `InMemoryCredentialStore` 同様、`key_id` 一覧のみ出力し、値は常に `"[REDACTED]"` とする。

---

## 6. Phase 9 テストケース一覧

外部 API 課金やネットワーク不安定性を排除し決定論的に検証するため、HTTP 通信層は **`wiremock`（ローカルループバックモック HTTP サーバー）** を用いて全ケースを実行する。

| ID | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- |
| `T-P01` | 正常系（OpenAI互換） | `wiremock` に対して `OpenAiCompatibleProvider` 経由で `AiOrchestrator::submit_prompt` を実行し、`tool_calls` からパッチ抽出→`WaitingForApproval` 到達（`Authorization` ヘッダに API キー、トレースには `[REDACTED]`） |
| `T-P02` | 正常系（Anthropic / Gemini） | Anthropic `tool_use` 応答・Gemini `x-goog-api-key` ヘッダ送信＋JSON 応答を `wiremock` で検証し、URL クエリに API キーが含まれないこと、正常に `ProposeLayoutPatchArgs` へ変換されることを確認 |
| `T-P03` | セキュリティ（ローカル遮断） | `ProviderKind::LocalLlm` に対し `https://api.openai.com/v1` や `http://192.168.1.10:11434`、または外部へ 302 リダイレクトするローカルサーバを指定した場合に加え、`127.0.0.2` / `localhost.` / `[::1]` 等の境界判定および `HTTP_PROXY` / `HTTPS_PROXY` 設定下でも `.no_proxy()` によりプロキシ送信されないことを確認すること |
| `T-P04` | 異常系（429 / Timeout） | `wiremock` で HTTP 429 および遅延タイムアウトを返し、それぞれ `AiProviderError::RateLimited` / `Timeout` となり `AiOrchestrator` が `Escalated` へ安全遷移すること |
| `T-P05` | 設定永続化（非機密） | `AiSettings` を保存・再読込して一致すること、`max_retries = 3` や未知フィールド付き JSON が拒否されること、保存ファイルに API キー文字列が含まれないこと |
| `T-P06` | CLI サブプロセス | モック用テストバイナリを `cli_command` + `cli_args` 分離で指定して `CliSubprocessProvider` を実行し、正常 JSON 取得・タイムアウト強制終了、および引数混在やメタ文字を含む不正 `cli_command` が設定検証で拒否されること |
| `T-P07` | 資格情報復元・マスク | `hydrate_known_key_ids` で `AiSettings` の登録済みキー ID 群から再起動後のストア状態を復元し、`list_known_key_ids()` の復帰と `all_secret_values()` 経由の `sanitize_secrets` マスクが継続動作すること（`delete_secret` 後は両一覧から除外） |
