# 01: AI 間取り設計の成功率改善・Draft Tool Engine ＆ MCP サーバー（`hap-mcp`）詳細設計

- **ステータス**: 設計合意済み（`/grill-me` 完了・設計 PR レビュー待ち）
- **対象ブランチ**: 設計 `plan/mcp-and-draft-tool-engine` → 実装 `app/mcp-and-draft-tool-engine`（Phase 8-1〜8-4 を 1 本の実装 PR で実施）
- **配置**: `design-document/008_plan-mcp-and-draft-tool-engine/`
- **関連正本**:
  - [AGENTS.md](../../AGENTS.md)
  - [docs/draft.md](../../docs/draft.md)
  - [design-document/core-architecture.md](../core-architecture.md)
  - [design-document/in-app-ai-architecture.md](../in-app-ai-architecture.md)
  - [design-document/005_plan-milestone1-5-ai-floorplan-quality/03-three-stage-pipeline-and-blueprint-compiler.md](../005_plan-milestone1-5-ai-floorplan-quality/03-three-stage-pipeline-and-blueprint-compiler.md)
  - 前段タスク: `design-document/007_suppress_command_prompt_window/`（PR #20）

---

## 1. 背景と課題（実機データに基づく事実）

Milestone 1.5（`005`）および `006` により品質検証ルール（`WALL-*`, `PLAN-*`, `STAIR-*`, `CIRC-*`, `LAW-*`）が大幅に厳格化された結果、**破綻のない高品質な図面を担保できる反面、実機利用時に AI 提案が通りにくく白紙終了する弊害**が顕在化した。

### 1.1 実機再現事例（`bug-report/Untitled Project.hap-savefile`）
- 要件: 4人家族＋犬1匹、2階建て、1階生活完結（主寝室6〜8帖＋水回り独立）、1F/2Fトイレ、南ベランダ、32〜35坪コンパクト志向。
- 経過:
  1. ヒアリング（`ask_user_questions` 6問）: 13s・成功。
  2. Stage 1（`calculate_area_budget`）: 12s・成功（1F 9×13、2F 部分二階 7×11）。
  3. Stage 2（`plan_architectural_zoning`）: 16s・**0 エラーで成功**。
  4. Stage 3（`compile_floorplan_blueprint`）:
     - **試行 1/3（111s）**: 1F/2F の全居室・収納・水回り・階段・ベランダを整合させたほぼ完成の間取りを一発生成したが、**`[PLAN-002]`（2F 廊下比率 `22.8% > 20%`、わずか 2 マス超過）のみ**がハード `Error` 判定となり全棄却。
     - **試行 2/3（33s）**: 2F 廊下を削るために階段を動かしてしまい `[STAIR-002]`・`[STRUCT-003]` を破損。
     - **試行 3/3（30s）**: 階段を戻して再び `22.8%` で打ち切り → **合計 202 秒待機した挙句、図面が 1 ミリも表示されず白紙（`rev=0`）で `Escalated` 終了**。

### 1.2 構造的な 3 つの根本原因
1. **ハード制約とソフト品質の混同（All-or-Nothing 棄却）**:
   - 幾何破綻・重複・ロック違反・構造/階段破綻・孤立部屋のような致命エラーと、廊下比率 22.8% vs 20% のような設計トレードオフ品質が同一の `Error` になっており、小面積部分二階（ベランダ・吹抜除外後 57 マス）で構造的に避けにくい微超過だけで全没している。
2. **一発書き直し（One-Shot Blueprint）の非効率と副作用**:
   - 2 マスだけの修正でも毎回 1F＋2F 全座標 JSON をゼロから再出力させるため、30〜110 秒かかり別箇所（階段等）を壊しやすい。
3. **CLI プロバイダにおけるテキスト JSON エンベロープの限界**:
   - `agy` / `claude` / `codex` 等はネイティブなマルチターン Tool Calling / MCP 実行能力を持つにもかかわらず、プロンプト内テキスト JSON による 1 ターン擬似呼び出しに留まっている。

---

## 2. 設計目標と合意済み決定事項

| 項目 | 決定内容 |
| :--- | :--- |
| **008 スコープ** | 柱 1（ハード/ソフト検証分離＋最良ドラフト救済）＋ 柱 2（Rust Core `DraftToolEngine` 局所修正＋BYOK ツールループ）＋ 柱 3（独立バイナリ `hap-mcp`：Mode 1 アプリ内蔵 CLI 接続 ＋ Mode 2 外部 MCP クライアント接続）すべてを含める。 |
| **検証の線引き** | 幾何・構造・ロック・孤立部屋・実用不能寸法のみ Hard Error。`PLAN-002`（廊下比率）等は「軽微超過は Warning・極端超過（32% 超）のみ Error」の 2 段階しきい値とする。 |
| **警告残存時の UX** | ハードエラー 0・ソフト警告ありのドラフトは有界範囲（1〜2 手）で局所修正を試み、それでも残れば白紙にせず「警告一覧付き承認プレビュー」を提示（このまま承認／追加修正指示／却下）。 |
| **ツール順序** | Stage 1→2→3 の必須順序強制を外し、フラットな自由ツール設計＋プロンプトによる推奨フロー案内に移行する。 |
| **局所修正表現** | 二層サポート（新規・階再設計の下書きはグリッド局所編集ツール、既存図面の小改修は mm 単位 `apply_draft_patch`）。 |
| **有界制御と設定** | `max_tool_steps` は既定 `10`・AI 設定画面から `3〜20` で変更可能。同一 Hard Error 2 回連続で打ち切る安全装置は常時維持。各ツール呼び出しを `AiActivityGroup` へリアルタイム逐次表示。 |
| **MCP バイナリ** | 独立クレート・独立バイナリ `hap-mcp`（`crates/hap-mcp`）、Tauri 配布時は同梱（Windows は `CREATE_NO_WINDOW` 適用）。 |
| **Mode 1（内蔵 CLI）** | セッション限定の一時設定（`agy --settings <temp.json>` / `claude --mcp-config <temp.json>` 等）でグローバル設定を汚さず動的接続。非対応 CLI や接続不可時は 007 テキストエンベロープへ自動フォールバック。 |
| **Mode 2（外部 MCP）** | 設定画面の「外部 MCP 連携を受け入れる」トグルで明示オプトイン（既定 OFF）。ON 時のみ Loopback HTTP（`127.0.0.1:<ephemeral_port>`）＋起動毎ランダム Bearer トークン＋PID 付き discovery ファイル（`ipc-session.json`）を起動。GUI 未起動時は元 `.hap-savefile` を直接上書きせず別名提案／ドラフトファイル出力へ自動フォールバック。 |
| **基本設計書 ＆ PR 方針** | 本設計 PR（`plan/mcp-and-draft-tool-engine`）で `core-architecture.md`・`in-app-ai-architecture.md` も同時改訂。実装は `app/mcp-and-draft-tool-engine` で Phase 8-1〜8-4 を 1 本の実装 PR にまとめて実施。 |

---

## 3. アーキテクチャ不変条件との整合性（`design-doc-check`）

| 不変条件 | 適合 | 根拠・境界設計 |
| :--- | :---: | :--- |
| **Rust Core 集約** | 適合 | 検証のハード/ソフト分類、`DraftToolEngine`、`hap-mcp`（stdio MCP サーバー）、Loopback IPC ハンドラ、ロック保護、パッチ生成はすべて Rust Core 側（`hap-validator` / `hap-ai` / `hap-app-api` / `hap-mcp`）に集約する。 |
| **薄い Tauri UI** | 適合 | UI 層は「警告付き承認プレビュー」「AI 設定の `max_tool_steps`・外部 MCP トグル」「リアルタイム `AiActivityGroup` 表示」のみを担当し、業務ロジックやツール制御を持たない。 |
| **3D ビューワー分離** | 適合 | 3D ビューワー（Godot 等）は従来通り別プロセス＋`live-scene.json` 更新検知を維持。MCP 操作も人間承認後の確定モデル更新時のみ `live-scene.json` を更新する。 |
| **プラグイン境界** | 適合 | `Plugins/` とは独立。`hap-mcp` は Core の単一データモデル（または隔離された下書き）経由のみで操作する。 |
| **アプリ内 AI 安全装置** | 適合 | MCP 経由（Mode 1 / Mode 2）を含め、AI ツールが作用するのは常に**隔離された下書き（`DraftWorkspace`）**のみ。確定 `ProjectDocument` / 元 `.hap-savefile` への直接上書きを禁止し、`WAITING_FOR_APPROVAL`（差分プレビュー＋人間承認＋ロック保護＋冪等性キー＋Rust 決定論検証）を機械的に強制する。 |

---

## 4. 全体アーキテクチャ

```mermaid
flowchart TD
    subgraph UI["薄い UI 層 (hap-tauri / 将来 GPUI)"]
        CHAT["AIチャット・リアルタイム活動表示・警告付き承認プレビュー"]
        SET["AI設定 (max_tool_steps 3..=20 / 外部MCP受入トグル 既定OFF)"]
    end

    subgraph APP["hap-app-api (単一 ProjectDocument / ロック / 承認状態機械)"]
        CTRL["AppController"]
        IPC["Loopback IPC Server (127.0.0.1:0 + Bearer Token / オプトイン時のみ起動)"]
        QUEUE["PendingProposal (WAITING_FOR_APPROVAL)"]
    end

    subgraph CORE["Rust Core 共通エンジン"]
        DTE["DraftToolEngine (DraftWorkspace + 局所修正ツール + 検証キャッシュ)"]
        VAL["hap-validator (Hard Error / Soft Warning 2段階分離 + Score)"]
        ENG["hap-engine (PatchBatch / ロック保護 / Dry-Run)"]
    end

    subgraph AGENTS["AI 実行経路（同一 DraftToolEngine を共有）"]
        BYOK["アプリ内 BYOK マルチターンループ (OpenAI / Gemini / Anthropic / Local)"]
        MCP["hap-mcp 独立バイナリ (ローカル stdio MCP サーバー)"]
        CLI["アプリ内蔵 CLI (agy / claude / codex 等・一時設定で動的接続)"]
        EXT["外部 MCP クライアント (Antigravity / Claude Code 等)"]
    end

    CHAT <--> CTRL
    SET <--> CTRL
    CTRL --> BYOK
    CTRL --> CLI
    CLI -- "MCP stdio (Mode 1)" --> MCP
    EXT -- "MCP stdio (Mode 2)" --> MCP
    BYOK --> DTE
    MCP --> DTE
    DTE --> VAL
    DTE --> ENG
    DTE -- "submit_draft_for_approval (Mode 1 / BYOK)" --> QUEUE
    MCP -- "GUI起動+受入ON時: Loopback HTTP + Bearer" --> IPC
    IPC --> QUEUE
    MCP -- "GUI未起動/OFF時: 別名提案/ドラフト出力 (元ファイル不変)" --> DRAFTFILE["<name>.pending-proposal.json / <name>.draft.hap-savefile"]
    QUEUE -- "人間承認後のみアトミック適用" --> CTRL
```

---

## 5. 柱 1: 検証ポリシーのハード制約 vs ソフト品質分離 ＆ 最良ドラフト救済

### 5.1 `ValidationProfile::BlueprintFull` ルール分類仕様

| 区分 | 対象ルール | `Severity` | 動作 |
| :--- | :--- | :--- | :--- |
| **Hard Error** | `ROOM-*`, `WALL-*`, `OPEN-*`, `STRUCT-*`, `STAIR-*`, `LOCK-*`, `PLAN-001`（内部空白）, `PLAN-003`（孤立部屋・動線断絶）, `PLAN-004`（飛び地）, `PLAN-005A/B`（最小設備・極小幅）, **`PLAN-002` 極端超過（後述）** | `Error` | 提出・承認不可。局所修正で解消を試み、解消できなければエスカレーション。 |
| **Soft Warning** | **`PLAN-002` 軽微超過（後述）**, `PLAN-005C`（形状・収納率）, `PLAN-006`（個室面積差）, `PLAN-007`（目標坪数乖離）, `PLAN-008`（2F 水回り直下）, `PLAN-009`（最大内接矩形）, `CIRC-*`（生活動線ホップ目安超過） | `Warning` | 品質スコア減点＋警告メッセージ付与。1〜2 手の有界局所修正を試みた後、残存しても承認プレビューへ提示可能。 |

### 5.2 `PLAN-002`（廊下比率）の 2 段階しきい値仕様
- `ValidationConfig` に以下を導入する（後方互換のため `#[serde(default)]` 付き）:
  - `max_hallway_ratio_percent`（既定 `20`）: **Warning しきい値**（小面積階：室内面積 `< 65` マス≒`32.5` 帖の 2F 以上では実効 Warning しきい値を `max(config, 25)` に自動緩和）。
  - `hard_max_hallway_ratio_percent`（既定 `32`）: **Hard Error しきい値**（この上限を超える極端な廊下肥大、または 2F 以上で廊下が最大居室面積を大幅に上回る極端破綻のみ `Error`）。
- `DesignBrief` で `StructureCost` が上位 2 軸のときも、Hard Error 上限は引き下げず **Warning しきい値強化（15%）＋品質スコア減点増** として可視化する。

### 5.3 最良ドラフト救済と警告付き承認 UX
1. `DraftWorkspace` は各ステップで `hard_error_count == 0` となった最新・最高スコア（`PlanQualityScore::total` 最大、同点は Warning 数最小）のスナップショットを `best_valid_draft` として保持する。
2. `hard_error_count == 0` かつ `warning_count > 0` の場合:
   - AI へ「ハードエラーは 0 件、残存 Warning は以下の通り。1〜2 手の局所修正で改善するか、妥当なら `submit_draft_for_approval` で提出せよ」と通知する。
   - `max_tool_steps` 到達または改善打ち切り時でも、`best_valid_draft` が存在すれば白紙 `Escalated` にせず **`WAITING_FOR_APPROVAL` へ自動フォールバック提出** する。
3. UI（`AiDiffPreviewCard`）:
   - `PendingProposal.report` の `Warning` 一覧と品質スコアを表示し、「このまま承認」「チャットで追加修正を指示」「却下」の 3 択を提示する。

---

## 6. 柱 2: Rust Core 共通 `DraftToolEngine`（下書き作業台＋局所修正ツール群）

### 6.1 `DraftWorkspace` 構造（`crates/hap-ai/src/draft_engine.rs`）
- ベースとなる確定 `ProjectDocument`（`PatchEngine` スナップショット＋ロック集合＋`ValidationConfig`）を不変参照として保持。
- 状態フィールド:
  - `area_budget: Option<AreaBudgetReport>`
  - `zoning_plan: Option<ZoningPlan>`
  - `current_blueprint: Option<CompileFloorplanBlueprintArgs>`（グリッド表現の現在下書き）
  - `current_patch_batch: Option<PatchBatch>`（最新のコンパイル済みまたは直接作成パッチ）
  - `last_validation: Option<ValidationReport>`
  - `last_score: Option<PlanQualityScore>`
  - `best_valid_draft: Option<SavedDraftCandidate>`（`hard_error_count == 0` 最良版）
  - `steps_used: u8` / `max_tool_steps: u8`（設定範囲 `3..=20`、既定 `10`）
  - `consecutive_same_hard_error: Option<(Vec<String>, u8)>`（同一 Hard Error 2 回連続で打ち切り）

### 6.2 フラットツール群仕様（全 13 ツール）

| ツール名 | 入力概要 | 動作・返却 |
| :--- | :--- | :--- |
| `get_project_context` | `{}` | 敷地条件・接道/主採光・既存階要約・ロック要素・`DesignBrief`・動線方針を返却 |
| `calculate_area_budget` | `CalculateAreaBudgetArgs` | 各階推奨グリッド・部屋別面積バジェットを計算し `DraftWorkspace.area_budget` へ保存 |
| `plan_architectural_zoning` | `ZoningPlan` | ゾーニング妥当性を検証し `DraftWorkspace.zoning_plan` へ保存（必須前提にはしない推奨ステップ） |
| `apply_draft_blueprint` | `CompileFloorplanBlueprintArgs` | Blueprint をコンパイル・`dry_run`・検証・スコア算出し、Hard/Soft 診断＋各階 ASCII グリッド＋各室畳数・廊下率を即返却 |
| `inspect_draft` | `{ floor_index?: i32 }` | 現在の下書きの ASCII グリッド・各室メトリクス・建具・階段・Hard/Soft 診断・スコアを返却 |
| `reassign_draft_cells` | `{ floor_index, from_room_key, to_room_key, rect: GridRect }` | 下書きグリッド上の指定矩形セルを `from_room_key` から `to_room_key` へ付け替え（他室・階段を維持したまま自動再コンパイル＆検証返却） |
| `resize_draft_room` | `{ floor_index, room_key, rects: Vec<GridRect>, name?, kind? }` | 指定部屋の矩形リストのみ差し替えて再コンパイル＆検証返却 |
| `adjust_draft_opening` | `{ floor_index, action: "add"\|"update"\|"remove", ... }` | 下書き内の指定ドア・窓の追加・位置/幅/開き勝手変更・削除を行い再コンパイル＆検証返却 |
| `adjust_draft_stair` | `{ stair: BlueprintStairSpec }` | 下書き内の階段配置・形状・向きのみ更新（2F 吹抜と自動連動）し再コンパイル＆検証返却 |
| `apply_draft_patch` | `ProposeLayoutPatchArgs` | 既存図面の小改修（mm 単位 `PatchOp`）を下書きへ適用・`dry_run`・非退行検証結果を返却 |
| `ask_user_questions` | `AskUserQuestionsArgs` | ヒアリング質問カードを確定結果として記録しターン終了 |
| `propose_design_brief` / `propose_circulation_preferences` | 既存スキーマ準拠 | 承認制の設計方針・動線方針更新パッチを提出してターン終了 |
| `submit_draft_for_approval` | `{ rationale: String }` | 現在の下書き（または `best_valid_draft`）が Hard Error 0 件であることを再検証し、`PendingProposal`（`WAITING_FOR_APPROVAL`）として確定してターン終了 |

### 6.3 ツールループ制御とリアルタイム進捗
- **BYOK HTTP プロバイダ**: `run_ai_agent` 内のマルチターン Function Calling ループが `DraftToolEngine::execute_tool(name, args_json)` を直接呼び出し、ツール実行ごとに `AiActivityEvent`（`AiActivityKind::ToolCall` / `Validation` / `Retry`）をチャネルへ即時送出して `AiActivityGroup` へリアルタイム表示する。
- **設定項目追加（`AiSettings`）**:
  - `#[serde(default = "default_max_tool_steps")] pub max_tool_steps: u8`（既定 `10`、バリデーション範囲 `3..=20`）。
  - `#[serde(default)] pub external_mcp_enabled: bool`（既定 `false`＝明示オプトイン）。
- **有界安全装置**:
  - `steps_used >= max_tool_steps` または同一の Hard Error ルール集合が **2 回連続** した時点でループを強制終了する。終了時、`best_valid_draft` があれば `WAITING_FOR_APPROVAL` へ昇格、無ければ `Escalated` へ遷移。

---

## 7. 柱 3: 独立ローカル MCP サーバー `hap-mcp`（Mode 1 ＆ Mode 2）

### 7.1 クレート構成とプロトコル（`crates/hap-mcp`）
- **新規クレート**: `crates/hap-mcp`（依存: `hap-model`, `hap-validator`, `hap-engine`, `hap-storage`, `hap-ai`, `tokio`, `serde`, `serde_json`, `reqwest` — `hap-tauri` には依存しない）。
- **プロトコル**: MCP（Model Context Protocol）JSON-RPC 2.0 over **stdio**（`initialize`, `notifications/initialized`, `tools/list`, `tools/call`, `ping`）。
- **バイナリ同梱**: `hap-mcp`（Windows: `hap-mcp.exe`）を `hap-tauri` と同一ディレクトリ（または Tauri sidecar 規約パス）へ配置。アプリ側からの起動時は Windows で必ず `CREATE_NO_WINDOW` を付与。

### 7.2 Mode 1: アプリ内蔵 CLI プロバイダ向けエフェメラル MCP 接続
- **起動フロー**:
  1. `AgyCliProvider`（および対応 CLI プロバイダ）が実行開始時、一時ディレクトリ内に以下を作成:
     - `session-input.json`: 確定 `ProjectDocument` スナップショット＋ロック＋`ValidationConfig`＋`max_tool_steps`（**API キー・秘密情報は一切含めない**）。
     - `session-outcome.json` 出力先パス。
     - `activity-events.jsonl`（リアルタイム進捗ストリーム：親プロセスが tail して `AiActivityEvent` を UI へ逐次転送）。
     - セッション限定の一時 MCP 設定ファイル `mcp-settings.json`（`hap-mcp --mode ephemeral --input <session-input.json> --output <session-outcome.json> --events <activity-events.jsonl>` を登録）。
  2. CLI をセッション限定設定で起動（グローバル設定を一切変更しない）:
     - `agy`: `--settings <mcp-settings.json>`（＋ `--sandbox`, `--disable-slash-commands`）
     - `claude`: `--mcp-config <mcp-settings.json> --strict-mcp-config`（対応時）
     - ※ 実装フェーズ冒頭で実機 `agy --settings` の `mcpServers` 読み込み仕様を検証し、未対応・接続エラー時や非対応 CLI（`ollama`, `opencode` 等）の場合は **007 のテキストエンベロープ経路へ自動フォールバック** する。
  3. 終了後、親プロセスが `session-outcome.json` から決定論検証済み `DetachedAiOutcome`（`PendingProposal` / `QuestionCard` / `activities` / `trace`）を読み取り、一時ファイルを確実削除する。

### 7.3 Mode 2: 外部 MCP クライアント接続（ハイブリッド IPC ＋ ファイルフォールバック）

#### ① GUI 側 Loopback IPC サーバー（`hap-app-api` / `hap-tauri`）
- **明示オプトイン（既定 OFF）**: AI 設定画面の「外部 MCP 連携を受け入れる（ローカル限定）」トグルが ON のときのみ、`127.0.0.1:0`（エフェメラルポート）で最小限の HTTP/JSON サーバーを起動する。
- **認証と Discovery**:
  - 起動ごとに暗号論的乱数 256-bit Bearer トークンを生成。
  - `app_local_data_dir/ipc-session.json` に `{ "pid": ..., "port": ..., "token": "...", "protocol_version": 1, "project_path": ... }` を所有者限定権限で書き出し、GUI 終了時・トグル OFF 時に削除する。
  - 全エンドポイントで `Authorization: Bearer <token>` を定数時間比較で検証し、不一致は `401 Unauthorized` で即拒否する。
- **公開エンドポイント（すべて読み取りまたは承認キュー投入のみ、確定モデル直接変更エンドポイントは設けない）**:
  - `GET /v1/health`: 生存・バージョン・現在プロジェクト要約確認
  - `GET /v1/context`: 現在の `ProjectDocument` スナップショット＋ロック一覧＋`DesignBrief` 取得
  - `POST /v1/proposals`: `hap-mcp` が検証済みの `PendingProposal`（`PatchBatch` + `idempotency_key` + `rationale` + `ValidationReport`）を GUI の承認キュー（`WAITING_FOR_APPROVAL`）へ投入し、`DomainEvent::AiStateChanged` で差分プレビューを自動表示する。

#### ② 外部起動時のハイブリッド動作（`hap-mcp --project <path.hap-savefile>`）
1. `hap-mcp` 起動時、`ipc-session.json` が存在し `GET /v1/health` が応答（かつ対象プロジェクト一致、または `--attach-gui` 指定）していれば **IPC モード** として動作し、`submit_draft_for_approval` で GUI の差分プレビューへ直接提案を送り込む。
2. GUI 未起動・受け入れトグル OFF・別プロジェクト指定時は **ファイルフォールバックモード** として動作し、元の `<name>.hap-savefile` は読み取り専用として絶対に上書きせず、以下のいずれか（既定: `.pending-proposal.json`、オプション `--output-draft` で別名 `.hap-savefile`）を原子的書き込みで出力する:
   - `<name>.pending-proposal.json`（GUI の「提案を読み込む」または次回プロジェクト起動時の提案検知から `WAITING_FOR_APPROVAL` で差分プレビュー＆承認可能）。
3. AI 設定画面で外部 MCP 連携を ON にした際、Antigravity / Claude Code 等へそのまま貼り付けられる接続コマンド例（`hap-mcp --attach-gui` / `hap-mcp --project "<path>"`）を表示する。

---

## 8. 実装フェーズ計画（1 本の実装 PR `app/mcp-and-draft-tool-engine` 内での段階コミット）

1. **Phase 8-1（検証ポリシー＆救済）**:
   - `hap-validator`: `PLAN-002` の 2 段階しきい値（`max_hallway_ratio_percent` Warning / `hard_max_hallway_ratio_percent` Error、小面積 2F 補正）および `BlueprintFull` Hard/Soft 整理。
   - `hap-ai`: `best_valid_draft` 保持とハードエラー 0 時の警告付き承認フォールバック。
   - 再現回帰テスト: `Untitled Project.hap-savefile` と同条件（2F 廊下 22.8%）で白紙終了せず承認プレビューへ到達することを検証。
2. **Phase 8-2（`DraftToolEngine` ＆ BYOK マルチターンループ）**:
   - `hap-ai`: `DraftWorkspace`、`DraftToolEngine`（13 ツール）、`reassign_draft_cells` / `resize_draft_room` / `adjust_draft_opening` / `adjust_draft_stair`、`AiSettings.max_tool_steps`（3..=20 既定 10）と `external_mcp_enabled`（既定 false）。
   - `run_ai_agent` をフラットツールループ＋リアルタイム `AiActivityEvent` 配信へ刷新。
   - `frontend`: AI 設定画面へ `max_tool_steps` 入力と外部 MCP オプトイントグル追加、`AiDiffPreviewCard` の警告表示強化。
3. **Phase 8-3（`crates/hap-mcp` Mode 1：アプリ内蔵 CLI MCP 接続）**:
   - `crates/hap-mcp` 新規作成（MCP JSON-RPC 2.0 stdio サーバー）。
   - `agy` 等 CLI プロバイダの一時設定による動的 MCP 接続＋`activity-events.jsonl` リアルタイム中継＋未対応時 007 テキストエンベロープ自動フォールバック。
4. **Phase 8-4（Mode 2：Loopback IPC ＋ ファイルフォールバック）**:
   - `hap-app-api` / `hap-tauri`: オプトイン Loopback HTTP IPC サーバー（Bearer 認証・`ipc-session.json` 管理・`POST /v1/proposals` 承認キュー連携）＋ `.pending-proposal.json` 読み込み対応。
   - `hap-mcp`: `--attach-gui` / `--project` ハイブリッド起動と元ファイル不変保証。
5. **Phase 8-5（総合検証）**:
   - 全クレート `cargo test` / `cargo clippy -- -D warnings` / `cargo fmt --check`、フロントエンド `typecheck` / `lint` / `test` / `build`、2 層 Evals 回帰確認。

---

## 9. テスト・セキュリティ検証計画

- **検証緩和＆救済テスト（`hap-validator` / `hap-ai`）**:
  - 2F 廊下比率 `22.8%`（部分二階）→ `PLAN-002` は `Warning`、Hard Error は 0 件。
  - 廊下比率 `35.0%` → `PLAN-002` は `Error`（極端破綻は確実に拒否）。
  - 孤立部屋（`PLAN-003`）・階段干渉（`STRUCT-003` / `STAIR-002`）・ロック違反 → 引き続き `Error` で厳格拒否。
- **局所修正ツールテスト（`hap-ai`）**:
  - `apply_draft_blueprint` → `PLAN-002` 22.8% 発生 → `reassign_draft_cells` 1 手で 2 マスを納戸へ移譲 → 他室・階段・建具が壊れず `0 Error / 0 Warning` になることを決定論検証。
  - `max_tool_steps` 上限・同一 Hard Error 2 回連続打ち切り・`best_valid_draft` 救済の境界テスト。
- **MCP ＆ IPC セキュリティテスト（`hap-mcp` / `hap-app-api`）**:
  - stdio JSON-RPC `initialize` / `tools/list` / `tools/call` ラウンドトリップ。
  - Bearer トークン不正・欠落時の `401 Unauthorized` 拒否。
  - 外部 MCP トグル OFF 時に Loopback IPC が起動しないこと、`ipc-session.json` が生成されないこと。
  - ファイルフォールバック時に元の `.hap-savefile` の SHA-256 が 1 バイトも変化しないこと。
  - MCP 一時ファイルおよび `session-input.json` に API キー等の秘密情報が一切含まれないこと。
