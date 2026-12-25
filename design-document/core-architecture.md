# Core（基本ソフト）基本設計書

本書は `house-archi-pilot` の **Milestone 1：Core（基本ソフト）** におけるアーキテクチャ全体像・クレート分割・データフロー・境界設計を定める基本設計書である。
企画要件は [企画草案 (docs/draft.md)](../docs/draft.md)、開発・運用ルールは [AGENTS.md](../AGENTS.md)、アプリ内AIの安全方針は [アプリ内AI組み込み設計方針 (in-app-ai-architecture.md)](./in-app-ai-architecture.md) を正本とする。

---

## 1. 目的とスコープ

### 1.1 Milestone 1（Core）の対象範囲
`docs/draft.md` 第5章「Mile Stone 1：Core（基本ソフト）」に基づき、単独で動作し将来の 3D 化・図面展開・積算・各種計算の基盤となる以下を実装対象とする。

1. **敷地・配置設計**: 土地形状（多角形）、方位（真北角）、道路付け、建ぺい率・容積率・高さ制限の基本条件設定と適合判定。
2. **2D間取り設計**: 階・部屋・壁・柱・建具（ドア・窓）・階段の配置、寸法編集、および決定論的整合性チェック。
3. **立体・構造基礎データ保持**: 2D図面から自動・半自動で保持される階高・天井高・屋根形状・勾配・工法（木造軸組等）パラメータ。
4. **AIチャット＆プロパティ編集**: BYOK（Bring Your Own Key）による自然言語ヒアリング・間取り差分パッチ生成（承認制＋ロック保護）、および部材単位のプロパティ編集・ロック設定。
5. **リアルタイム概算表示（簡易）**: 床面積（吹抜・施工面積係数含む）およびグレードに応じた概算金額のリアルタイム表示。
6. **保存・外部連携基盤**: 独自プロジェクト保存形式 `.hap-savefile`（ZIP + JSON + アセット）の入出力、および別プロセス 3D ビューワー向けの更新検知用スナップショット出力。

### 1.2 将来拡張（Milestone 2 / 3・Low / Lower）への備え
- **Milestone 2（High）**: 3Dビューワー（Godot 等）、立面図・断面図、仕上表、数量表/概算積算。Core は各部屋・壁・建具・屋根の 3D 高さと仕様参照ID・`plugin_extensions` スロットを初期から保持する。
- **Milestone 3（Middle）**: 建具表、設備表、電気/給排水設備図、構造（壁量）/省エネ/換気計算書。Core の計算トリガー機構および `hap-validator`（即時検証）とは分離された手動バッチ計算インターフェースの拡張点を用意する。
- **将来拡張（Low / Lower）**: 確認申請書類、地盤連携、各種伏図・軸組図・施工図・プレカット図。現時点では Core のデータモデルに破壊的変更を加えず拡張可能な設計（`schema_version` + 名前空間付き `plugin_extensions`）のみ意識し、実装スコープからは除外する。

---

## 2. アーキテクチャ不変条件（Core Invariants）

[AGENTS.md](../AGENTS.md) 第4章の絶対ルールに基づき、Core 全体の設計を以下の 5 原則に固定する。

1. **Core 集約（Rust）**:
   - 建築データモデル、整数ベース幾何計算、整合性・法規制チェック、差分パッチ適用・ロック保護・Undo/Redo、概算計算、AI通信（BYOK）、ファイルI/O（`.hap-savefile` / ライブスナップショット）はすべて **Rust Core** に集約する。
2. **薄い UI（Tauri → 将来 GPUI 載せ替え対応）**:
   - UI 層（初期実装: Tauri + WebView）は業務ロジック・幾何計算・整合性検証を一切持たず、Rust Core が公開する `hap-app-api`（`UiCommand` 送信と Read-Only `ViewModel` / `DomainEvent` 受信）のみに依存する。これにより将来 **Rust GPUI** へ移行する際も UI 層の差し替えのみで完結する。
3. **3D ビューワーの別プロセス分離**:
   - Godot 等の 3D ビューワーは本体と独立した別プロセス・別ウィンドウとして起動する。本体が原子的書き込みで出力する `live-scene.json`（および関連アセット）の更新を 3D 側が検知して自動再読み込みすることで、ウィンドウ埋め込みトラブルを回避する。
4. **プラグイン境界（Core 単一モデル経由）**:
   - `Plugins/` 配下の拡張機能（宣言的定義 / WASM / 別プロセス）は Core の単一データモデルを参照し、自プラグイン専用名前空間へ追記するのみとする。プラグイン同士の直接通信や他プラグイン領域の書き換えを禁止する。
5. **アプリ内 AI の安全装置**:
   - BYOK HTTP 経由・アプリ内蔵 MCP（Mode 1）・外部 MCP クライアント（Mode 2）のいずれにおいても、AI による確定モデル／元 `.hap-savefile` への直接上書きを禁止し、「隔離下書き作業台（`DraftToolEngine`）での構造化ツール実行（`max_tool_steps` 3..=20 既定 10、同一 Hard Error 2 回連続で打ち切り）→ Rust 決定論的整合性・ロック検査（GUI 側再検証含む）→ `WAITING_FOR_APPROVAL`（UI 差分プレビュー）→ 人間承認 → 冪等性キー確認付き原子的適用」のパイプラインを強制する。

---

## 3. Cargo ワークスペース構成と依存関係（DAG）

テスト駆動で下位層から順に組み上げられるよう、循環依存を禁止した厳格な DAG（有向非巡回グラフ）としてクレートを分割する。

```mermaid
flowchart TD
    M["hap-model (ID / Mm / ドメイン型 / Lock)"]
    G["hap-geometry (整数2D幾何 / 交差 / 面積)"]
    V["hap-validator (整合性 / 法規制 / 診断)"]
    E["hap-engine (パッチ / ロック保護 / UndoRedo)"]
    S["hap-storage (.hap-savefile / 3D連携出力)"]
    EST["hap-estimator (リアルタイム簡易概算)"]
    AI["hap-ai (BYOK / 狭ツール / 承認状態機械)"]
    PA["hap-plugin-api (読取ビュー / 名前空間追記)"]
    APP["hap-app-api (UiCommand / ViewModel / Event / Opt-in IPC)"]
    MCP["hap-mcp (独立ローカル stdio MCP サーバー)"]
    TAURI["hap-tauri (薄いTauriシェル / GPUI置換対象)"]

    G --> M
    V --> M
    V --> G
    E --> M
    E --> V
    S --> M
    EST --> M
    EST --> G
    AI --> M
    AI --> V
    AI --> E
    PA --> M
    APP --> M
    APP --> V
    APP --> E
    APP --> S
    APP --> EST
    APP --> AI
    APP --> PA
    MCP --> M
    MCP --> V
    MCP --> E
    MCP --> S
    MCP --> AI
    TAURI --> APP
```

### クレート責務一覧

| クレート名 | 主な責務 | 実装 Phase |
| :--- | :--- | :--- |
| `hap-model` | 座標・寸法型 `Mm(i64)`、型安全 ID、`ProjectDocument`、敷地・建物・階・部屋・壁・柱・建具・階段・屋根・ロック・エラー型、`DesignBrief`・`AiActivityItem`、`#[serde(deny_unknown_fields)]` 厳格スキーマ | Phase 0〜2, 1.5 |
| `hap-geometry` | `i128` 中間計算を用いた 2D 整数幾何（Shoelace 面積、線分交差、多角形閉合・自己交差・包含判定、ドア開閉軌跡干渉） | Phase 1, 3 |
| `hap-validator` | 敷地・建ぺい率/容積率/高さ制限、部屋閉合、寸法整合、建具干渉、上下階壁ズレ・オーバーハング分離・通し柱・階段乗降整合、`WALL-*` / `PLAN-*` 品質検証と `ValidationProfile` 切替・`ValidationReport` 生成 | Phase 1, 3, 1.5a-1 |
| `hap-engine` | `PatchBatch` / `PatchOp` の原子的適用、`LockedElementViolation` 強制拒否、`idempotency_key` 重複防止、`ValidationProfile` 連携・非退行判定、Undo/Redo スタック | Phase 4, 1.5a-1 |
| `hap-storage` | `.hap-savefile`（ZIP + `manifest.json` + `project.json` + `assets/`）の原子的保存・読込・SHA-256 検証・マイグレーション、3D 連携 `live-scene.json` 出力 | Phase 5 |
| `hap-estimator` | 延床面積（吹抜・施工面積係数）およびグレード別単価に基づくリアルタイム概算計算・内訳出力 | Phase 6 |
| `hap-ai` | `LlmProvider` トレイト（BYOK・暗号化 Vault）、共通 `DraftToolEngine`（隔離下書き作業台・局所修正ツール・Blueprint コンパイラ）、有界ツールループ（`max_tool_steps`・同一エラー 2 回連続打ち切り）、`WAITING_FOR_APPROVAL` 状態機械、別 AI レビュー（1.5b）、実行トレース・2 層 Evals | Phase 7, 9, 17, 18, 1.5, 1.5c (008) |
| `hap-mcp` | `DraftToolEngine` をローカル stdio（JSON-RPC 2.0）で公開する独立 MCP サーバーバイナリ。アプリ内蔵 CLI 向けエフェメラル接続（Mode 1）および外部 MCP クライアント接続（Mode 2：オプトイン Loopback IPC／別名提案ファイル出力）を提供し、確定モデルの直接上書きを禁止する | 1.5c (008) |
| `hap-plugin-api` | `Plugins/` マニフェスト読込、`ReadOnlyModelView`、`PluginExtensionPatch`（自名前空間のみ追記可） | Phase 8 |
| `hap-app-api` | 薄い UI 向けのファサード（`AppController`、`UiCommand`、`ViewModel`、`DomainEvent`）、サニタイズ済み診断レポート出力、外部 MCP 連携用オプトイン Loopback IPC（Bearer 認証・受信側再検証）。手動性能計算トリガー枠も保持 | Phase 8, 1.5c (008) |
| `hap-tauri` | Tauri コマンドバインディングとウィンドウ初期化・`hap-mcp` 同梱管理のみを行う最薄シェル（業務ロジック保持禁止） | Phase 8, 1.5c (008) |

---

## 4. データフローと座標・永続化の原則

### 4.1 座標・単位の正本
- **長さ・座標**: すべてミリメートル単位の符号付き 64bit 整数 `Mm(i64)` とし、浮動小数点誤差による閉合判定や壁ズレ判定の揺らぎを排除する。木造標準モジュール（`910mm` 尺モジュール / `1000mm` メーターモジュール）は入力補助およびグリッドスナップ設定として保持する。
- **面積・角度・勾配**: 外積や三角関数を伴う面積（`m²`）・方位角・屋根勾配の算出結果のみ `f64` を用いる（幾何判定の比較自体は可能な限り `i128` 整数演算で完結させる）。

### 4.2 単一データモデルと即時同期
すべての画面タブ（間取り図・Properties・概算表示・診断一覧・AI差分プレビュー）は `AppController` が管理する単一の `ProjectDocument` を参照する。
- **即時更新（軽量）**: パッチ適用確定（`revision` インクリメント）のたびに、`hap-validator` による即時整合性チェック・`hap-estimator` による簡易概算・`hap-storage` による 3D ライブスナップショット更新・各 `ViewModel` 更新が同期/イベント配信される。
- **手動実行（重量）**: Milestone 3 以降の壁量計算・省エネ計算等は即時更新から切り離し、UI 上の明示的な計算実行コマンド経由で非同期ジョブとして実行する構造を `hap-app-api` に予約する。

### 4.3 プロジェクト保存形式（`.hap-savefile`）
他ソフトウェアとの拡張子衝突（例：HarmonyOS の `.hap`）を避けるため、独自プロジェクトファイルの拡張子は **`.hap-savefile`** とする。内部は標準 ZIP コンテナであり、AI による構造解析および別プロセス 3D ビューワーからのアセット参照を容易にするため、人間の可読性と整合性検証を両立した JSON + SHA-256 マニフェスト構成をとる。

---

## 5. 詳細設計ドキュメント構成

`design-document/001_plan-core-design/` 配下に、実装・テスト順に参照可能な 5 つの詳細設計書を配置する。

1. [01. Phase ロードマップとテスト戦略](./001_plan-core-design/01-phase-roadmap-and-test-plan.md)
   - Phase 0〜8 の段階的実装順序、TDD サイクル、各 Phase の必須テスト項目と CI ゲート
2. [02. ドメインデータモデルと座標系](./001_plan-core-design/02-domain-model-and-coordinates.md)
   - 座標系・ID 体系・`ProjectDocument` 全エンティティ型定義・ロック継承仕様
3. [03. 幾何計算と決定論的整合性チェック](./001_plan-core-design/03-geometry-and-validation.md)
   - `i128` 整数幾何アルゴリズム・診断モデル・`SITE/ROOM/DIM/OPEN/STRUCT/LOCK` ルール定義
4. [04. パッチ適用・永続化・簡易リアルタイム概算](./001_plan-core-design/04-patch-persistence-and-estimation.md)
   - 差分パッチエンジン（冪等性・ロック保護・Undo/Redo）・`.hap-savefile` / 3D 連携・概算エンジン
5. [05. アプリ内 AI・薄い UI・プラグイン境界](./001_plan-core-design/05-ai-ui-and-plugin-boundaries.md)
   - `hap-ai` 状態機械と BYOK 契約、`hap-app-api` / Tauri 境界、`hap-plugin-api` 隔離契約

また、後続フェーズの詳細設計は連番フォルダ配下へ格納する（詳細設計間の矛盾は新しい連番を優先する）：
- `002_plan-milestone1-gui-and-byok/` — Phase 9〜13（BYOK 実プロバイダ・Tauri v2 GUI・2D キャンバス）
- `003_plan-milestone1-brushup/` — Phase 14〜17（Milestone 1 抜け漏れ監査＆VS Code レイアウト刷新）
- `004_milestone1-ai-ux-and-security/` — Phase 18（暗号化 Vault・Cline 式 BYOK・マルチセッション AI チャット）
- `005_plan-milestone1-5-ai-floorplan-quality/` — **Milestone 1.5（Phase 1.5a-1 / 1.5a-2 / 1.5b）**：安全装置正本化・3 ステージ非対称 Blueprint コンパイラ・2 層 Evals・アクティビティ UI・`DesignBrief`・別 AI レビュー
- `006_implement_stairs_floorplan/` — 階段 9 プリセット・開口・主要設備・静的動線・法規検証・AI Web 検索・マルチモーダル VLM レビュー
- `007_suppress_command_prompt_window/`（PR #20）— Windows CLI コンソールウィンドウ抑止・AI エンベロープ解析堅牢化・サニタイズ済み診断レポート出力
- `008_plan-mcp-and-draft-tool-engine/` — **Phase 1.5c (008)**：検証の Hard/Soft 分離＋最良ドラフト救済・Rust Core 共通 `DraftToolEngine`・独立ローカル MCP サーバー（`hap-mcp` Mode 1 / Mode 2）
