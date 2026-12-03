# 03. Tauri v2 実ランタイムと IPC 契約（Phase 10〜11 対象）

本書は、UI 層（初期: Tauri v2 + WebView、将来: Rust GPUI）と Rust Core の唯一の境界である `hap-app-api` の GUI 向け拡張（Phase 10）、および `hap-tauri` への Tauri v2 実ランタイム統合・Capabilities/CSP・配布ビルド仕様（Phase 11）を定める。

関連基本設計：[Core 基本設計書](../core-architecture.md) §2 / [05. アプリ内 AI・薄い UI・プラグイン境界](../001_plan-core-design/05-ai-ui-and-plugin-boundaries.md) §2

---

## 1. クレート境界不変条件（GPUI 載せ替え保証）

1. **`hap-tauri` の単一内部依存維持**:
   - `hap-tauri` の `Cargo.toml` に含まれる `hap-*` 依存は **`hap-app-api` のみ** とする（`hap-model` や `hap-ai` への直接依存も禁止し、既存の `workspace_crate_dependency_dag_and_tauri_boundary_are_enforced` テストを維持する）。
2. **業務ロジックゼロの原則**:
   - `hap-tauri` が行うのは以下のみとする：
     - `tauri::Builder` によるウィンドウ生成と `AppState`（`Arc<Mutex<AppController>>` / `Arc<dyn ManagedCredentialStore>` / 実行中 AI キャンセルハンドル）の登録
     - `#[tauri::command]` 関数から `AppController` への 1:1 委譲
     - 受け取った `Vec<DomainEvent>` を `app.emit("hap://domain-event", ...)` で配信
     - ネイティブファイル選択/保存ダイアログ（`.hap-savefile` フィルタ付き）の呼び出し
3. **Cargo Feature 分離**:
   - `hap-tauri` はデフォルトでは従来の軽量 Headless テスト（`TauriShell`）を維持し、`tauri-gui` feature で Tauri v2 実ランタイムを有効化する。これにより Linux CI でのコア単体テスト高速化と GUI ビルドの両立を図る。

```toml
# crates/hap-tauri/Cargo.toml（Phase 11 想定構成）
[features]
default = []
tauri-gui = ["dep:tauri", "dep:tauri-plugin-dialog", "dep:tokio"]
```

---

## 2. `hap-app-api` GUI 向け拡張仕様（Phase 10）

### 2.1 現行実装からの拡張差分
Phase 8 完了時点の `hap-app-api` に対し、GUI 画面で必要となる以下を追加する（既存バリアント・既存テスト `T-U02` との後方互換を維持）。

1. **選択要素 (`SelectionTarget`) と選択プロパティ (`SelectedElementProperties`)**:
   - `SelectionTarget`: `None`, `Site`, `Roof`, `Floor(FloorId)`, `Room(RoomId)`, `Wall(WallId)`, `Column(ColumnId)`, `Opening(OpeningId)`, `Stair(StairId)`
   - `PropertiesViewModel` に以下を追加：
     - `can_undo: bool`, `can_redo: bool`
     - `is_dirty: bool`（`NewProject` / `OpenProject` / `SaveProject` で `false`、編集・AI 承認・ロック変更・プラグイン拡張適用で `true`）
     - `current_file_path: Option<String>`
     - `active_floor_id: Option<FloorId>`
     - `selection: SelectionTarget`
     - `selected_properties: Option<SelectedElementProperties>`（選択中要素の現在値と `is_effectively_locked: bool`）
2. **描画向け DTO 拡充（`FloorViewDto`）**:
   - 現行の `rooms`, `walls` に加え、`columns: Vec<ColumnViewDto>`, `openings: Vec<OpeningViewDto>`（ドア開閉軌跡の描画用パラメータ含む）, `stairs: Vec<StairViewDto>`, `site: SiteViewDto`, `roof: RoofViewDto` を `FloorplanViewModel` へ追加。フロントエンドがモデル計算を行わずそのまま描画できるよう Rust 側でスカラー・ロック状態を解決して渡す。
3. **新規 `UiCommand` バリアント**:
   - `SelectElement { target: SelectionTarget }`
   - `SetActiveFloor { floor_id: FloorId }`
   - `UpdateAiSettings { settings: AiSettings }`
4. **グリッドスナップ補助純粋関数（Core 集約）**:
   - `pub fn snap_point_to_grid(point: Point2, grid: ModuleGrid) -> Point2` を `hap-app-api`（または `hap-model`）に配置し、UI 側で計算ロジックを重複実装しない。
5. **非同期 AI 実行＆キャンセル管理**:
   - `AppController` 経由で `AiSettings` を保持・永続化し、`dispatch_ai_prompt_with_active_profile(&mut self, prompt, cancel_signal)` によって `ProviderFactory` から生成した実プロバイダで非同期実行できるようにする。
   - キャンセル時は進行中タスクを中断し、`AiWorkflowState::Idle`（または `Escalated { reason: "cancelled_by_user" }`）へ安全復帰させ、`ProjectDocument` は無傷に保つ。
6. **AI 設定・資格情報関連の `ViewModel` 情報**:
   - `ai_settings: AiSettings`（非機密プロフィールのみ）
   - `configured_secret_keys: Vec<String>`（登録済み `key_id` 一覧のみ。**API キー値は絶対に含めない**）

### 2.2 `DomainEvent` 拡張
既存の `DocumentUpdated`, `AiStateChanged`, `Saved`, `LiveSceneSynced`, `HeavyCalculationQueued`, `ErrorOccurred` に加え、長時間の非同期 AI 実行や選択変化を即時通知できるよう以下を追加・活用する。
- `SelectionChanged { target: SelectionTarget }`
- `AiSettingsUpdated`

---

## 3. Tauri v2 IPC コマンド & イベント契約（Phase 11）

全コマンド引数・戻り値は JSON シリアライズされ、不明フィールドを拒否（`#[serde(deny_unknown_fields)]`）する。

### 3.1 `#[tauri::command]` 一覧

| コマンド名 | 引数 | 戻り値 (`Result<T, String>`) | 説明 |
| :--- | :--- | :--- | :--- |
| `get_view_model` | なし | `ViewModel` | 現在の全画面向け Read-Only スナップショットを取得 |
| `dispatch_command` | `command: UiCommand` | `TauriDispatchResponse` (`events`, `view_model`) | 同期コマンド（新規/保存/読込/編集/Undo/Redo/ロック/承認/却下/選択）を実行 |
| `submit_ai_prompt` | `prompt: String` | `TauriDispatchResponse` | 設定済みアクティブプロバイダへ非同期 AI 提案要求を送信し、`WAITING_FOR_APPROVAL` または `Escalated` まで実行 |
| `cancel_ai_prompt` | なし | `bool` | 実行中の AI リクエストへキャンセル要求を送出 |
| `get_ai_settings` | なし | `AiSettingsViewDto` (`settings`, `configured_secret_keys`) | 現在の非機密 AI 設定と登録済みキー ID 一覧を取得 |
| `update_ai_settings` | `settings: AiSettings` | `AiSettingsViewDto` | 設定検証・`ai-settings.json` への原子的保存・コントローラ反映 |
| `store_api_key` | `key_id: String, api_key: String` | `SecretRef` | `OsKeyringCredentialStore` へ API キーを登録（メモリやログへ残さず `SecretRef` のみ返却） |
| `delete_api_key` | `key_id: String` | `()` | OS 資格情報ストアから対象キーを削除 |
| `pick_open_file` | なし | `Option<String>` | ネイティブ「開く」ダイアログ（`.hap-savefile` フィルタ固定） |
| `pick_save_file` | `default_name: Option<String>` | `Option<String>` | ネイティブ「保存」ダイアログ（`.hap-savefile` 拡張子固定） |

### 3.2 バックエンド → フロントエンド イベント配信
- **イベント名**: `"hap://domain-event"`
- **ペイロード**: `DomainEvent`（`DocumentUpdated`, `AiStateChanged`, `Saved`, `LiveSceneSynced`, `SelectionChanged`, `AiSettingsUpdated`, `HeavyCalculationQueued`, `ErrorOccurred`）
- **起動時 3D 連携ディレクトリ初期化**: OS アプリローカルデータ配下（例: `$APPDATA/house-archi-pilot/live-scene/`）を既定の `live_scene_dir` として `AppController` へ渡し、ドキュメント変更・保存・読込のたびに `live-scene.json` を自動同期する。

---

## 4. Tauri v2 セキュリティ設定（Capabilities / CSP）

`crates/hap-tauri/tauri.conf.json` および `crates/hap-tauri/capabilities/default.json` において最小権限原則を徹底する。

1. **CSP（Content Security Policy）**:
   - `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ipc: http://ipc.localhost;`
   - フロントエンド（WebView）から外部 LLM API（`api.openai.com` 等）へ直接 `fetch` することを CSP で禁止し、すべての AI 通信を Rust Core 経由に強制する。
2. **Capabilities 最小権限**:
   - `core:default`（最小限のイベント・ウィンドウ操作）
   - `dialog:allow-open`, `dialog:allow-save`（ファイル選択はダイアログ経由のみ許可）
   - `@tauri-apps/plugin-fs` や `plugin-shell` の任意パス/任意コマンド権限は**付与しない**（I/O はすべて `hap-storage` の `.hap-savefile` 検証経路のみ）。

---

## 5. 配布パッケージ・リリースフォルダ構成とテスト計画

### 5.1 配布出力構成
1. **ポータブルフォルダ（`release/`）**:
   - `cargo build -p hap-tauri --features tauri-gui --release` により生成された実行ファイルを `release/`（`.gitignore` 管理外）へ配置。
   - 構成：`hap-tauri.exe`（または各 OS バイナリ）、`LICENSE-MIT`、`LICENSE-APACHE`、`Plugins/`。
2. **Tauri インストーラ / バンドル（任意ビルド）**:
   - `cargo tauri build` による Windows（NSIS / MSI）、macOS（DMG / .app）、Linux（AppImage / .deb）の生成に対応できるよう `tauri.conf.json` の `bundle` 設定を整備する。

### 5.2 Phase 10〜11 テストケース一覧

| ID | 対象 Phase | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-T01` | Phase 10 | 状態遷移 | `NewProject`→`ApplyHumanPatch`（`is_dirty == true`）→`SaveProject`（`is_dirty == false`）と `SelectElement` による `selected_properties` ロック継承一致 |
| `T-T02` | Phase 10 | スナップ補助 | `snap_point_to_grid` が `Shaku910`（910mm）・`Meter1000`（1000mm）・`Custom` で最近接グリッド座標を返すこと |
| `T-T03` | Phase 10 | 非同期 AI＋キャンセル | `AppController` 経由で `AiSettings` を切り替え、`wiremock` への送信およびキャンセル時に `ProjectDocument` が不変であること |
| `T-T04` | Phase 11 | IPC 境界 | 全 IPC DTO の `#[serde(deny_unknown_fields)]` 検証と、`hap-tauri` が `hap-app-api` 以外の `hap-*` クレートに依存しない DAG テスト通過 |
| `T-T05` | Phase 11 | GUI 特徴ビルド | `cargo check -p hap-tauri --features tauri-gui` がエラー・警告なしで通過し、`capabilities` に過剰権限が含まれないこと |
