# 01. Phase 9〜13 ロードマップと CI/CD 拡張計画

本書は、既に完了・マージ済みの **Milestone 1（Core）Rust 基盤（Phase 0〜8：`001_plan-core-design`）** に続き、ユーザーがデスクトップ上で直接操作し実 LLM（BYOK）と協働できる完成状態へ到達するための **Phase 9〜Phase 13** の段階的実装順序・テスト方針・CI 拡張基準を定義する。

全体アーキテクチャおよび 5 つの不変条件は [Core 基本設計書](../core-architecture.md)、AI 安全方針は [アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) を正本とする。

---

## 1. 現状（Phase 0〜8 完了）と残スコープ

| 区分 | 完了状態 | 内容 |
| :--- | :--- | :--- |
| **Phase 0〜8（001 完了）** | 完了・マージ済み | `hap-model`, `hap-geometry`, `hap-validator`, `hap-engine`, `hap-storage`, `hap-estimator`, `hap-ai`（トレイト＋`MockLlmProvider`＋状態機械）, `hap-plugin-api`, `hap-app-api`（`AppController`）, `hap-tauri`（Headless `TauriShell`） |
| **Phase 9〜13（002 対象）** | 本設計書の対象 | 実 BYOK LLM プロバイダ通信・OS 資格情報ストア、`hap-app-api` GUI 拡張、Tauri v2 実ランタイム統合、VS Code 風フロントエンド UI、2D インタラクティブ間取りキャンバス、配布パッケージ生成 |

---

## 2. Phase 9〜13 依存関係（DAG）とブランチ構成

各 Phase は `app/m1-phase<N>` ブランチ（`.worktree/app-m1-phase<N>`）または統合ブランチで、**Red（失敗テスト先書き）→ Green（最小実装）→ Gate（決定論的チェック）** の TDD サイクルで組み上げる。

```mermaid
flowchart TD
    P8["Phase 0-8: Rust Core 基盤 (完了済み)"]
    P9["Phase 9: BYOK 実プロバイダ & OS 資格情報ストア (hap-ai)"]
    P10["Phase 10: AppController GUI 拡張 (hap-app-api)"]
    P11["Phase 11: Tauri v2 実ランタイム統合 (hap-tauri)"]
    P12["Phase 12: フロントエンド基盤 & VS Code 風シェル UI"]
    P13["Phase 13: 2D 間取りキャンバス & E2E 配布検証"]

    P8 --> P9
    P9 --> P10
    P10 --> P11
    P10 --> P12
    P11 --> P13
    P12 --> P13
```

| Phase | 実装ブランチ名 | 主な対象 | 前提 Phase |
| :--- | :--- | :--- | :--- |
| **Phase 9** | `app/m1-phase9` | `crates/hap-ai`（HTTP/CLI 実プロバイダ、ローカル接続制限、`OsKeyringCredentialStore`、`AiSettings`） | Phase 0〜8 |
| **Phase 10** | `app/m1-phase10` | `crates/hap-app-api`（AI 設定/資格情報管理、選択・スナップ補助、Undo/Redo 可否・dirty フラグ・キャンセル枠、`DomainEvent` 拡張） | Phase 9 |
| **Phase 11** | `app/m1-phase11` | `crates/hap-tauri`（`tauri-gui` feature、`tauri.conf.json`、Capabilities/CSP、IPC コマンド、ネイティブファイルダイアログ、配布ビルド） | Phase 10 |
| **Phase 12** | `app/m1-phase12` | `frontend/`（React + TypeScript + Vite 骨格、VS Code 風レイアウト、Properties、AI Chat＋差分承認 UI、BYOK 設定モーダル、診断パネル、概算バー） | Phase 10 |
| **Phase 13** | `app/m1-phase13` | `frontend/`（SVG 2D 間取りキャンバス、グリッドスナップ、ドラッグ編集、AI 差分オーバーレイ、診断ジャンプ）＋ Tauri/WebView E2E 検証＋配布パッケージ | Phase 11, 12 |

---

## 3. 各 Phase の実装項目・必須テスト・完了ゲート

### Phase 9: BYOK 実 LLM プロバイダ & OS 資格情報ストア
- **対象**: `crates/hap-ai`
- **詳細仕様**: [02. BYOK 実プロバイダと資格情報管理](./02-byok-providers-and-credentials.md)
- **実装項目**:
  - `AiSettings` / `ProviderProfile`（`#[serde(deny_unknown_fields)]`）と非機密設定ファイル `ai-settings.json` の原子的保存/読込
  - `OpenAiCompatibleProvider`（OpenAI / OpenRouter / ローカル LLM 共通）、`AnthropicProvider`、`GeminiProvider`、`CliSubprocessProvider`
  - ローカル LLM（`is_local() == true`）選択時の外部通信遮断（`url::Host` によるループバック限定・リダイレクト禁止・`.no_proxy()` によるプロキシ遮断）
  - `OsKeyringCredentialStore`（`keyring` クレートによる OS 資格情報ストア実装、CI 用 `InMemoryCredentialStore` と完全差し替え可能）
- **必須テスト項目**:
  - `wiremock` 等のローカルモック HTTP サーバーを用いた OpenAI / Anthropic / Gemini プロトコル往復・429/タイムアウトハンドリング
  - ローカルプロバイダ設定で外部ホスト URL（例: `https://api.openai.com`）を指定した際の機械的拒否（`NetworkBlockedForLocal`）
  - `ai-settings.json` 保存物に API キー平文が含まれず、`SecretRef` のみ格納されること
- **完了ゲート**: `cargo test -p hap-ai` / `cargo clippy --workspace --all-targets -- -D warnings`

---

### Phase 10: `hap-app-api` GUI 向け拡張
- **対象**: `crates/hap-app-api`
- **詳細仕様**: [03. Tauri v2 実ランタイムと IPC 契約](./03-tauri-runtime-and-ipc-contract.md) §2
- **実装項目**:
  - `SelectionTarget`（未選択 / 部屋 / 壁 / 柱 / 建具 / 階段 / 敷地 / 屋根）と `SelectedElementProperties` による選択状態＋編集対象パラメータの `PropertiesViewModel` 展開
  - `PropertiesViewModel` / `ViewModel` への `can_undo`, `can_redo`, `is_dirty`, `current_file_path`, `ai_settings`, `configured_secret_keys`, `last_ai_trace` 追加
  - `UiCommand` 拡張（`SelectElement`, `SetActiveFloor`, `UpdateAiSettings` 等）および `snap_point_to_grid`（Rust Core 側のグリッドスナップ補助純粋関数）
  - 非同期 AI 実行キャンセル用トークン（`CancellationToken` 相当）管理と `ProviderFactory`（`AiSettings` + `CredentialStore` から実プロバイダを生成）
- **必須テスト項目**:
  - 選択要素切り替えに伴う `PropertiesViewModel` のロック継承フラグ整合
  - `is_dirty` の遷移（新規/開く=`false` → 編集/承認=`true` → 保存=`false` → Undo で元状態に戻っても編集履歴管理が破綻しないこと）
  - `AiSettings` 更新後に `SubmitAiPrompt` がモック HTTP プロバイダ経由で `WaitingForApproval` まで到達すること
- **完了ゲート**: `cargo test -p hap-app-api`

---

### Phase 11: Tauri v2 実ランタイム統合（`hap-tauri`）
- **対象**: `crates/hap-tauri`、`Cargo.toml`
- **詳細仕様**: [03. Tauri v2 実ランタイムと IPC 契約](./03-tauri-runtime-and-ipc-contract.md) §1, §3〜5
- **実装項目**:
  - Cargo feature 分離：`default = []`（既存の Headless `TauriShell` テストを高速維持）、`tauri-gui = ["dep:tauri", "dep:tauri-plugin-dialog", "dep:tokio"]`
  - `tauri.conf.json`、Capabilities（最小権限：ダイアログ＋アプリ独自コマンドのみ、フロントエンドからの直接ファイルシステム任意アクセス禁止）、CSP 設定
  - `#[tauri::command]` 薄アダプタ群（`AppController` と `CredentialStore` を `tauri::State` で保持し、1:1 で委譲するのみ）
  - `DomainEvent` の `AppHandle::emit("hap://domain-event", ...)` 配信
  - `release/` フォルダおよび Tauri バンドル出力手順の更新
- **必須テスト項目**:
  - `hap-tauri` の `Cargo.toml` が引き続き `hap-app-api` 以外の `hap-*` クレートに依存しないこと（既存 DAG 境界テスト維持）
  - `tauri-gui` feature 有効化時のコンパイル通過（`cargo check -p hap-tauri --features tauri-gui`）
  - IPC 契約シリアライズ往復テスト（全コマンド引数・戻り値・イベントの `#[serde(deny_unknown_fields)]` 検証）
- **完了ゲート**: `cargo test --workspace` / `cargo check -p hap-tauri --features tauri-gui`

---

### Phase 12: フロントエンド基盤 & VS Code 風シェル UI
- **対象**: `frontend/`
- **詳細仕様**: [04. フロントエンド UI と 2D 間取りキャンバス設計](./04-frontend-ui-and-2d-canvas.md) §1〜2, §4〜5
- **実装項目**:
  - `frontend/package.json`（React 19 + TypeScript strict + Vite 6 + Zustand + Vitest + Testing Library）
  - `src/api/client.ts`（Tauri IPC 呼び出しと開発用モック境界）
  - VS Code ベースレイアウト：左アクティビティバー、上部ツールバー（新規/開く/保存/Undo/Redo/グリッド表示）、メインタブ枠、右サイドバー（AI Chat / Properties タブ）、下部パネル（診断一覧）、ステータスバー（延床・坪・概算金額・未保存状態）
  - **Properties パネル**: 選択部材パラメータ編集（`ApplyHumanPatch` 送信）＋ロック切替（`SetLock` 送信）
  - **AI Chat & BYOK 設定モーダル**: プロンプト送信、状態表示（生成中/承認待ち/エスカレーション）、`WAITING_FOR_APPROVAL` 時の差分リストと承認/却下ボタン、API キーの OS ストア登録/削除フォーム
- **必須テスト項目**:
  - Vitest コンポーネントテスト：AI `WAITING_FOR_APPROVAL` 状態で承認/却下ボタンが表示され、クリック時に期待される IPC コマンドのみ発行されること
  - ロック済み要素選択時に Properties 入力がロック表示になること
  - `npm run lint`, `npm run typecheck`, `npm run test`, `npm run build` 全通過
- **完了ゲート**: `frontend/` の全 npm チェック通過

---

### Phase 13: 2D インタラクティブ間取りキャンバス & E2E 配布検証
- **対象**: `frontend/`, `crates/hap-tauri`
- **詳細仕様**: [04. フロントエンド UI と 2D 間取りキャンバス設計](./04-frontend-ui-and-2d-canvas.md) §3
- **実装項目**:
  - SVG ベース 2D 間取りキャンバス：右手系 `Mm(i64)` ↔ スクリーン座標変換、パン・ズーム、910mm/1000mm グリッド描画
  - レイヤー描画：敷地・真北方位・接道、部屋ポリゴン（壁芯基準）＋室名、壁・柱、建具（ドア開閉扇形/引き戸帯含む）、階段、ロックアイコン
  - インタラクティブ編集：部屋・壁・建具・柱の選択、新規配置ツール、ドラッグ移動プレビュー→ドロップ確定時に単一 `PatchBatch` 送信
  - **AI 差分ビジュアルオーバーレイ**：追加（緑）・移動/変更（青）・削除（赤）の半透明プレビュー描画
  - **診断クリックジャンプ**：下部パネルの診断項目クリックで該当階へ切り替え、対象 `location` へキャンバス中心を移動・ハイライト
  - `main` マージ想定の統合 E2E 確認および `release/` リリースビルド検証
- **必須テスト項目**:
  - 純粋座標変換ユニットテスト（`mmToScreen` / `screenToMm` の往復一致、+Y 北反転の正確性）
  - 編集操作→`PatchBatch` 生成ユニットテスト（ドラッグ確定が `ApplyHumanPatch` 1 バッチに変換され、フロント側で独自計算していないこと）
  - E2E スモーク（GUI 起動→新規プロジェクト→部屋追加→AI 提案プレビュー→承認→`.hap-savefile` 保存）
- **完了ゲート**: Rust（`default` + `tauri-gui`）＋ Frontend 全チェック通過

---

## 4. CI/CD パイプライン拡張方針（`.github/workflows/ci.yml`）

既存の [ci.yml](../../.github/workflows/ci.yml) の仕組みを活かし、以下の通り段階的に有効化する。

| ジョブ | Phase 9〜10 | Phase 11〜13 以降 | 備考 |
| :--- | :--- | :--- | :--- |
| `hygiene` | 既存のまま | 既存のまま | UTF-8（BOMなし）・YAML 構文検証 |
| `secret-scan` | 既存のまま | 既存のまま | テストコード含め秘密文字列誤検知防止 |
| `rust` | `fmt`, `clippy`, `test` | 左記 + Linux Tauri 依存 (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`) 導入後に `--features tauri-gui` チェックを追加 | `detect` ジョブの既存判定を継続 |
| `frontend` | `skipping`（`package.json` 未配置のため自動スキップ） | `frontend/package.json` 追加により**自動有効化**（`npm ci`, `lint`, `typecheck`, `test`, `build`） | `detect` が `frontend_dir=frontend` を自動検出 |
| `quality-gate` | 既存のまま | 既存のまま | `hygiene`・`secret-scan`・`rust`・`frontend` の全通過を必須化 |

> [!IMPORTANT]
> Linux CI で `hap-tauri --features tauri-gui` をチェックする場合、Ubuntu ランナーへ WebKitGTK 等のシステムパッケージ導入ステップを `ci.yml` に追加する必要がある。これは **Phase 11 の事前合意** を得た上で最小変更として実施する。
