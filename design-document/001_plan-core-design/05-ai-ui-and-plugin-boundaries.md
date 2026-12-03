# 05. アプリ内 AI・薄い UI・プラグイン境界（Phase 7〜8 対象）

本書は `hap-ai`（BYOK・ツール契約・承認状態機械）、`hap-app-api` / `hap-tauri`（薄い UI 境界）、および `hap-plugin-api`（プラグイン隔離契約）の詳細仕様を定める。
AI 安全装置の全体方針は [アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) を参照すること。

---

## 1. アプリ内 AI 統合（`hap-ai` — Phase 7）

### 1.1 BYOK プロバイダ抽象化と秘密情報隔離
```rust
#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn provider_id(&self) -> &str; // "openai", "anthropic", "gemini", "openrouter", "local_llm", "cli"
    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError>;
}
```
- **秘密情報隔離**: API キーやトークンは OS 資格情報ストア（または暗号化設定領域）を抽象化する `CredentialStore` からのみ `SecretRef` 経由で取得し、`LlmRequest`・プロンプト・`AiRunTrace`・エラーメッセージには絶対に出力しない（構造化ログ出力時は `[REDACTED]` マスクを強制）。
- **ローカルモデル保証**: ローカル LLM プロバイダ選択時は外部ネットワークエンドポイントへの接続を許可しない。

### 1.2 狭い責務のツール契約（Read / Write提案の分離）
LLM へ公開するツールは責務を分離し、直接モデルを書き換えるツールは一切公開しない。

| 種別 | ツール名 | 引数 / 戻り値概要 |
| :--- | :--- | :--- |
| **Read** | `get_site_constraints()` | 敷地境界・真北・接道・建ぺい率/容積率/高さ制限を JSON で返却 |
| **Read** | `get_floorplan_summary(floor_index)` | 指定階の部屋・壁・柱・建具・階段のサマリを返却（備考欄は非命令データ扱い） |
| **Read** | `get_locked_elements()` | 階・部屋・部材単位の有効ロック一覧（解決済み ID 群）を返却 |
| **Write提案** | `propose_layout_patch(patches, idempotency_key, rationale)` | `#[serde(deny_unknown_fields)]` で `PatchBatch` として検証し、プレビュー候補を生成 |

### 1.3 承認待ち状態機械と有界自動修正ループ（最大 2 回）

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> CollectingContext : "StartProposal(prompt)"
    CollectingContext --> GeneratingPatch : "ContextReady"
    GeneratingPatch --> Validating : "PatchProposed"
    GeneratingPatch --> Escalated : "ProviderError / InvalidSchema"
    Validating --> WAITING_FOR_APPROVAL : "ValidationPassed"
    Validating --> GeneratingPatch : "Violation && retry_count < 2"
    Validating --> Escalated : "Violation && retry_count >= 2"
    WAITING_FOR_APPROVAL --> Applied : "HumanApprove(idempotency_key, base_revision == current)"
    WAITING_FOR_APPROVAL --> Escalated : "RevisionConflict(base_revision != current)"
    WAITING_FOR_APPROVAL --> Rejected : "HumanReject"
    Applied --> Idle : "Reset"
    Rejected --> Idle : "Reset"
    Escalated --> Idle : "Reset"
```

- **プロンプト待ち禁止と楽観ロック保護**: `Validating` 通過後は提案生成時点の `base_revision: u64` を保持した状態で必ずアプリ状態 `WAITING_FOR_APPROVAL` で強制停止し、`HumanApprove` コマンドを受けるまで `ProjectDocument` を 1 バイトも変更しない。承認待ち中に人間が手動編集・ロック変更・Undo/Redo 等を行い `document.revision != base_revision` となった場合、`ApproveAiProposal` 実行時に `RevisionConflict` として適用を拒否（古いパッチの無条件反映を禁止し、最新状態での再検証・再提案を要求）する。
- **有界リトライ**: 整合性違反（`hap-validator`）またはロック違反（`LOCK-001`）が発生した場合、生の `ValidationReport` を LLM へ返却して再生成を最大 **2 回**（計 3 試行まで、設定で上限変更可だが無制限禁止）試み、超過時は `Escalated` として人間に診断理由を提示して停止する。

### 1.4 実行トレース（`AiRunTrace`）
1 回の AI 提案実行ごとに `run_id`, `provider_id`, `model_name`, `prompt_version`, `tool_calls`, `retry_count`, `validation_reports`, `token_usage`, `stop_reason`, `latency_ms` を記録し、不具合時の回帰テスト生成に利用できる形式とする（秘密情報・個人情報はサニタイズ済み）。

---

## 2. 薄い UI 境界（`hap-app-api` / `hap-tauri` — Phase 8）

将来の **Rust GPUI** への載せ替えを無痛で行うため、UI 層と Core の境界を **Command + Read-Only ViewModel + DomainEvent** に厳格限定する。

### 2.1 `AppController` インターフェース（`hap-app-api`）
```rust
pub enum UiCommand {
    NewProject { name: String, grid: ModuleGrid },
    OpenProject { path: PathBuf },
    SaveProject { path: PathBuf },
    ApplyHumanPatch { batch: PatchBatch },
    Undo,
    Redo,
    SetLock { target: LockTarget, locked: bool },
    SubmitAiPrompt { prompt: String },
    ApproveAiProposal { run_id: String, idempotency_key: String, expected_base_revision: u64 },
    RejectAiProposal { run_id: String },
    TriggerHeavyCalculation { kind: CalculationKind }, // Milestone 3 向け拡張枠
}
```
- **Read-Only `ViewModel`**:
  - `FloorplanViewModel`: 描画用座標・部屋/壁/建具/階段のフラット化された表示 DTO とロック状態フラグ
  - `PropertiesViewModel`: 選択中要素の編集可能パラメータとロック状態
  - `DiagnosticsViewModel`: `ValidationReport`（クリックジャンプ先 `floor_id` / `location` 含む）
  - `EstimateViewModel`: `EstimateSummary`
  - `PendingAiDiffViewModel`: `WAITING_FOR_APPROVAL` 中の `base_revision`・追加・移動・削除プレビュー差分と変更理由
- **`DomainEvent`**: `DocumentUpdated { revision }`, `AiStateChanged`, `Saved`, `LiveSceneSynced`, `ErrorOccurred`

### 2.2 `hap-tauri` の責務制約
- `hap-tauri` は `AppController` インスタンスをアプリ状態として保持し、Tauri `#[tauri::command]` から `controller.dispatch(cmd)` と `controller.view_model()` を 1:1 で呼び出すだけの薄いアダプタとする。
- フロントエンド（TypeScript / WebView）に面積計算・建ぺい率判定・ロック判定・パッチ結合ロジックを書くことを禁止する。

---

## 3. プラグイン境界（`hap-plugin-api` — Phase 8）

`docs/draft.md` 第3章・第4章に基づき、実行ファイル配下の `Plugins/` ディレクトリから拡張機能を読み込むための安全な境界を定義する。

### 3.1 マニフェストと実行形態
各プラグインは `Plugins/<plugin-id>/plugin.toml`（または `manifest.json`）を持ち、以下を宣言する。
- `id: PluginId`, `version: String`, `min_core_schema: u32`
- `kind`: `Declarative`（JSON/YAML 定義：仕上マスタ等）/ `Wasm`（OS 非依存計算・集計拡張）/ `ExternalProcess`（Godot 3D ビューワー、JWW 変換 CLI 等）
- `capabilities`: `read_model`, `append_namespace`, `add_editor_tab`, `register_heavy_calc`

### 3.2 単一モデル参照・自名前空間追記ルール
1. **読取専用ビュー (`ReadOnlyModelView`)**: Core はプラグインへ不変参照（またはシリアライズ済みスナップショット）のみを渡す。
2. **名前空間追記 (`PluginExtensionPatch`)**: プラグインがデータを書き戻す場合は、`ProjectDocument.plugin_extensions[plugin_id]` のみに書き込みを許可する。
3. **相互通信・本体改変の禁止**: プラグイン A がプラグイン B の `plugin_extensions[B]` を参照・変更すること、およびプラグインが Core の `building` / `site` / `locks` を直接書き換えることを `hap-plugin-api` 側で禁止・拒否する。

---

## 4. Phase 7〜8 テストケース一覧

| ID | 対象 Phase | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-A01` | Phase 7 | 承認フロー | `MockLlmProvider` が正常パッチ提案 → `WAITING_FOR_APPROVAL` 停止（モデル未変更）→ `Approve` 後に `revision` +1 |
| `T-A02` | Phase 7 | 有界リトライ | 1回目未閉合エラー → 生診断返却 → 2回目修正パッチで `WAITING_FOR_APPROVAL` 到達 |
| `T-A03` | Phase 7 | ループ打ち切り | 3回とも不正パッチを返すモックに対し、LLM 呼び出しが 3回（初回+リトライ2回）で停止し `Escalated` 遷移 |
| `T-A04` | Phase 7 | ロック保護 | ロック部屋変更を提案するモックに対し `LOCK-001` で拒否され、ロック部屋が 100% 非改変であること |
| `T-A05` | Phase 7 | セキュリティ | `Room.notes` 内のプロンプトインジェクション指示に対してロック要素不変、かつ `AiRunTrace` に API キー文字列が 0 件 |
| `T-A06` | Phase 7 | 楽観ロック保護 | `WAITING_FOR_APPROVAL` 中に人間が手動編集またはロック追加で `revision` を進めた後、`ApproveAiProposal` を実行すると `RevisionConflict` で拒否されモデル無変更 |
| `T-U01` | Phase 8 | プラグイン隔離 | プラグイン A による `plugin_extensions["plugin_a"]` 追記は成功し、`plugin_extensions["plugin_b"]` への書込要求は拒否 |
| `T-U02` | Phase 8 | 境界 E2E | `AppController` 単体（Tauri 起動なし）で新規作成→編集→AI承認→概算→`.hap-savefile` 保存/復元→`live-scene.json` 出力が完走 |
