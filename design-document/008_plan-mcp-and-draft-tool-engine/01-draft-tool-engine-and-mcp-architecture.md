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
| **Hard Error** | `SITE-*`（敷地閉合・はみ出し・建ぺい率/容積率/高さ制限）, `ROOM-*`（閉合・自己交差・重複）, `DIM-*`（階高・天井高・建具高矛盾）, `WALL-*`, `OPEN-*`, `STRUCT-*`, `STAIR-*`, `LOCK-*`, `CIRC-001`（玄関の屋外接続必須）, `CIRC-003`（個室・水回りの扉必須、`Bedroom <-> Storage` 除く）, `CIRC-004`（`strict_toilet_isolation=true` 時）, `PLAN-001`（内部空白）, `PLAN-003`（孤立部屋・動線断絶）, `PLAN-004`（飛び地）, `PLAN-005A/B`（最小設備・極小幅）, **`PLAN-002` 極端超過（後述）** | `Error` | 提出・承認不可。局所修正で解消を試み、解消できなければエスカレーション。 |
| **Soft Warning** | **`PLAN-002` 軽微超過（後述）**, `PLAN-005C`（形状・収納率）, `PLAN-006`（個室面積差）, `PLAN-007`（目標坪数乖離）, `PLAN-008`（2F 水回り直下）, `PLAN-009`（最大内接矩形）, `CIRC-002`（浴室↔洗面脱衣室直接接続）, `CIRC-003`（`Bedroom <-> Storage` のみ）, `CIRC-004`（既定 `strict_toilet_isolation=false` 時）, `LAW-001`（過大バルコニー）, `LAW-002`（居室採光目安）, 生活動線ホップ目安超過 | `Warning` | 品質スコア減点＋警告メッセージ付与。1〜2 手の有界局所修正を試みた後、残存しても承認プレビューへ提示可能。 |

### 5.2 `PLAN-002`（廊下比率）の 2 段階しきい値・小面積基準・スコア減点仕様
- `ValidationConfig` に以下を導入する（後方互換のため `#[serde(default)]` 付き）:
  - `max_hallway_ratio_percent`（既定 `20`）: **Warning しきい値**。
  - `hard_max_hallway_ratio_percent`（既定 `32`）: **Hard Error しきい値**（この上限を超える極端な廊下肥大のみ `Error`）。
- **小面積階の判定単位（正本＝実室内面積）**:
  - `ModuleGrid`（910mm / 1000mm / カスタム）の違いに依存しないよう、**吹抜（`Void`）・バルコニー（`Balcony`）を除外した実室内面積**（`i128` 整数計算の 2 倍面積基準で `< 54.0 m²`＝`108_000_000_000 mm²` 未満、910mm 尺モジュール換算で約 65 マス≒32.5 帖未満）を正本とする。
  - 2F 以上かつこの小面積条件を満たす階では、実効 Warning しきい値を `max(max_hallway_ratio_percent, 25)` へ自動緩和する。
- **2F 以上における廊下面積 vs 最大居室面積の 2 段階判定**:
  - `hallway_area > max_habitable_area`（`> 1.0x` 等倍超〜`<= 1.5x`）: `Severity::Warning`
  - `hallway_area * 2 > max_habitable_area * 3`（`> 1.5x` 超過、整数比較）: `Severity::Error`（極端破綻）
- **`PlanQualityScore` 減点幅との整合（決定論的比較のため定量化）**:
  - `PLAN-002` が `Warning` の場合: `-8` 点（`DesignBrief.priority_ranking` 上位 2 軸に `StructureCost` を含む場合は Warning しきい値を `15%` へ強化し減点幅を `-12` 点へ拡大、Hard Error 上限 `32%` は引き下げない）。
  - `PLAN-002` が `Error` の場合: `-15` 点（現行踏襲）。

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
  - `mode: DraftMode`（`Uninitialized` / `BlueprintGrid` / `IncrementalPatch` — **下書きセッション内でグリッド系と mm パッチ系を排他管理**）
  - `area_budget: Option<AreaBudgetReport>`
  - `zoning_plan: Option<ZoningPlan>`
  - `current_blueprint: Option<CompileFloorplanBlueprintArgs>`（グリッド表現の現在下書き）
  - `current_patch_batch: Option<PatchBatch>`（最新のコンパイル済みまたは直接作成パッチ）
  - `last_validation: Option<ValidationReport>`
  - `last_score: Option<PlanQualityScore>`
  - `best_valid_draft: Option<SavedDraftCandidate>`（`hard_error_count == 0` 最良版＋取得ステップ番号 `step_no` を保持）
  - `steps_used: u8` / `max_tool_steps: u8`（設定範囲 `3..=20`、既定 `10`）
  - `total_tool_calls: u16`（暴走防止の内部総コール数上限 `max_tool_steps * 3`、最大 `60`）
  - `consecutive_same_hard_error: Option<(Vec<String>, u8)>`（同一 Hard Error 2 回連続で打ち切り）
  - `frozen_outcome: Option<DraftTerminalOutcome>`（終端ツール成功後の凍結状態）

### 6.2 フラットツール群仕様（全 15 ツール）

- **Read ツールの公開方針**: LLM / MCP へ公開するプロジェクト状況読取ツールは `get_project_context` に統合し、既存の `get_site_constraints` / `get_floorplan_summary` / `get_locked_elements` は Rust Core 内部ヘルパー関数として維持する。

| ツール名 | 入力概要 | 動作・返却 |
| :--- | :--- | :--- |
| `get_project_context` | `{}` | 敷地条件・接道/主採光・既存階要約・ロック要素・`DesignBrief`・動線方針を一括取得（Mode 2 では最新 `revision` を再同期） |
| `calculate_area_budget` | `CalculateAreaBudgetArgs` | 各階推奨グリッド・部屋別面積バジェットを計算し `DraftWorkspace.area_budget` へ保存 |
| `plan_architectural_zoning` | `ZoningPlan` | ゾーニング妥当性を検証し `DraftWorkspace.zoning_plan` へ保存（必須前提にはしない推奨ステップ） |
| `apply_draft_blueprint` | `CompileFloorplanBlueprintArgs` | `DraftMode::BlueprintGrid` として Blueprint をコンパイル・`dry_run`・検証・スコア算出し、Hard/Soft 診断＋各階 ASCII グリッド＋各室畳数・廊下率を即返却 |
| `inspect_draft` | `{ floor_index?: i32 }` | 現在の下書きのモード・ASCII グリッド・各室メトリクス・建具・階段・Hard/Soft 診断・スコアを返却 |
| `reassign_draft_cells` | `{ floor_index, from_room_key, to_room_key, rect: GridRect }` | `BlueprintGrid` モード専用。指定矩形セルを `from_room_key` から `to_room_key` へ付け替え再コンパイル＆検証返却（**Fail-Closed 条件**: `rect` に `from_room_key` 以外のセル［他室・階段・範囲外・ロック領域］が含まれる場合、または移動後に `from_room_key` が 0 セルになる場合は即拒否） |
| `resize_draft_room` | `{ floor_index, room_key, rects: Vec<GridRect>, name?, kind? }` | `BlueprintGrid` モード専用。指定部屋の矩形リストのみ差し替えて再コンパイル＆検証返却 |
| `adjust_draft_opening` | `{ floor_index, kind: "door"\|"window", action: "add"\|"update"\|"remove", ... }` | `BlueprintGrid` モード専用。ドアは `(from, to)` 部屋キー組（`BlueprintDoor` 準拠）、窓は `(room, side, index?)`（`BlueprintWindow` 準拠）を識別キーとして追加・更新・削除し再コンパイル＆検証返却（対象不在・曖昧一致時は Fail-Closed 拒否） |
| `adjust_draft_stair` | `{ stair: BlueprintStair }` | `BlueprintGrid` モード専用。下書き内の階段配置・形状・向きのみ更新（2F 吹抜と自動連動）し再コンパイル＆検証返却 |
| `apply_draft_patch` | `ProposeLayoutPatchArgs` | `DraftMode::IncrementalPatch` 専用。既存図面の小改修（mm 単位 `PatchOp`）を下書きへ適用・`dry_run`・非退行検証結果を返却 |
| `reset_draft` | `{}` | 下書き状態・`mode`・`steps_used` を初期化（`BlueprintGrid` ↔ `IncrementalPatch` 切替や、Mode 2 常駐プロセスでの次ターン開始時に使用） |
| `ask_user_questions` | `AskUserQuestionsArgs` | ヒアリング質問カードを確定結果として記録し、下書きを凍結してターン終了 |
| `propose_design_brief` | `ProposeDesignBriefArgs` | 承認制の設計方針（`DesignBrief`）更新パッチを提出し、下書きを凍結してターン終了 |
| `propose_circulation_preferences` | `ProposeCirculationPreferencesArgs` | 承認制の動線方針・生活動線目標更新パッチを提出し、下書きを凍結してターン終了 |
| `submit_draft_for_approval` | `{ rationale: String, use_best_valid_draft?: bool }` | 既定（`use_best_valid_draft = false`）では**現在の下書きが Hard Error 0 件の場合のみ受理**し、Rust Core 側で `idempotency_key`（UUID v4）を自動採番して `PendingProposal`（`WAITING_FOR_APPROVAL`）へ提出・下書き凍結する。`use_best_valid_draft = true` 明示指定時のみ過去最良版（`best_valid_draft`）を採用する（暗黙のすり替えを禁止）。 |

- **モード排他ルール（`BlueprintGrid` vs `IncrementalPatch`）**:
  - `BlueprintGrid` モード中に `apply_draft_patch` が呼ばれた場合、または `IncrementalPatch` モード中にグリッド局所編集ツールが呼ばれた場合は、変更消失を防ぐため Fail-Closed で拒否し、`reset_draft` による明示切替を促す。

### 6.3 ツールループ制御・カウント対象・リアルタイム進捗
- **BYOK HTTP プロバイダ**: `crates/hap-ai/src/lib.rs` の `execute_detached_ai` / `execute_detached_ai_with_activities` 内のマルチターン Function Calling ループが `DraftToolEngine::execute_tool(name, args_json)` を直接呼び出し、ツール実行ごとに `AiActivityEvent`（`AiActivityKind::ToolCall` / `Validation` / `Retry`）をチャネルへ即時送出して `AiActivityGroup` へリアルタイム表示する。
- **設定項目追加（`AiSettings`）**:
  - `#[serde(default = "default_max_tool_steps")] pub max_tool_steps: u8`（既定 `10`、バリデーション範囲 `3..=20`）。
  - `#[serde(default)] pub external_mcp_enabled: bool`（既定 `false`＝明示オプトイン）。
- **`steps_used` のカウント対象（下限 `3` との整合）**:
  - `steps_used` は**下書き生成・編集系ツール**（`apply_draft_blueprint`, `reassign_draft_cells`, `resize_draft_room`, `adjust_draft_opening`, `adjust_draft_stair`, `apply_draft_patch`）のみをカウントする。
  - Read / 計画系（`get_project_context`, `calculate_area_budget`, `plan_architectural_zoning`, `inspect_draft`, `reset_draft`）および終端ツール（`submit_draft_for_approval`, `ask_user_questions`, `propose_*`）は `steps_used` 消費外とする。これにより設定下限 `3` でも「計画 → 下書き生成 → 局所修正 2 回 → 提出」が確実に完了できる。
  - あわせて Read 連打等による暴走を防ぐため、全ツール合計の内部ハード上限 `total_tool_calls <= max_tool_steps * 3`（最大 `60`）を Rust Core 側で強制する。
- **有界安全装置と自動救済の明示**:
  - `steps_used >= max_tool_steps`・内部総コール数上限到達・同一 Hard Error ルール集合の **2 回連続** のいずれかでループを強制終了する。
  - この自動打ち切り時に限り、`best_valid_draft`（Hard Error 0 件）が存在すれば `WAITING_FOR_APPROVAL` へ自動フォールバック昇格させ、UI および `rationale` へ「（自動救済: ステップ N の最良有効案を提出）」を明示付与する。有効ドラフトが無ければ `Escalated` へ遷移する。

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
  3. **原子的書き出し・状態凍結・救済**:
     - `best_valid_draft` が更新されるたび、および終端ツール（`submit_draft_for_approval` / `ask_user_questions` / `propose_*`）成功時に `session-outcome.json` を原子的書き出し（一時ファイル書き込み＋リネーム）する。これにより CLI が提出ツールを呼ばずにテキストのみで終了・タイムアウトした場合でも最良有効案を救済できる。
     - 終端ツール成功後は `DraftWorkspace` を凍結状態とし、CLI が追加の変更ツールを呼んだ場合は `"already_submitted: stop and return concise summary"` で拒否する。
     - プロセス終了後、親プロセスが `session-outcome.json` から `DetachedAiOutcome` を読み取り、一時ディレクトリを確実削除する。

### 7.3 Mode 2: 外部 MCP クライアント接続（ハイブリッド IPC ＋ ファイルフォールバック）

#### ① GUI 側 Loopback IPC サーバー（`hap-app-api` / `hap-tauri`）
- **明示オプトイン（既定 OFF）**: AI 設定画面の「外部 MCP 連携を受け入れる（ローカル限定）」トグルが ON のときのみ、`127.0.0.1:0`（エフェメラルポート）で最小限の HTTP/JSON サーバーを起動する。
- **認証・HTTP 防御・Discovery**:
  - 起動ごとに暗号論的乱数 256-bit Bearer トークンを生成。
  - **Discovery ファイルと stale 検知**: `app_local_data_dir/ipc-session.json`（Windows では `%LOCALAPPDATA%\house-archi-pilot\ipc-session.json` のユーザー限定ディレクトリ＋必要に応じ所有者限定 ACL、Unix は `0600`）へ `{ "pid": ..., "port": ..., "token": "...", "protocol_version": 1, "project_id": ..., "project_path": ... }` を原子的書き込みする。クラッシュ残存した stale ファイルは起動時・接続時に PID 生存確認＋`GET /v1/health` 疎通確認で判定し、GUI 再起動時に安全に上書き・終了時/トグル OFF 時に削除する。
  - **HTTP 防御（DNS Rebinding / CSRF / DoS 対策）**:
    - `Authorization: Bearer <token>` の定数時間比較（不一致は `401 Unauthorized`）。
    - `Host` ヘッダを `127.0.0.1:<port>` に厳格限定（不一致は `403 Forbidden`）。
    - `Origin` ヘッダを含むブラウザ由来リクエストは全拒否（`403 Forbidden`、CORS ヘッダは一切付与しない）。
    - リクエストボディ上限を `4 MiB` に制限（超過は `413 Payload Too Large`）。
- **公開エンドポイント（確定モデル直接変更エンドポイントは設けない）**:
  - `GET /v1/health`: 生存・バージョン・`project_id`・現在 `revision`・未承認提案有無の確認。
  - `GET /v1/context`: 現在の `ProjectDocument` スナップショット＋ロック一覧＋`DesignBrief` 取得。
  - `POST /v1/proposals`: 外部から受け取った提案（`project_id`, `base_revision`, `PatchBatch`, `rationale`）に対し、**GUI 側（`hap-app-api`）が外部の `ValidationReport` を一切信頼せず、必ず自ら `dry_run`＋ロック保護検査＋`hap-validator` 再検証を実行**する。
    - `project_id` 不一致または `base_revision != current_revision`（TOCTOU 競合）→ `409 Conflict`（現在 `revision` を返却し再同期を促す）。
    - すでに GUI 側に別の未承認 `WAITING_FOR_APPROVAL` が存在する場合 → 上書き禁止、`409 Conflict`（`reason: "pending_proposal_exists"`）で拒否。
    - GUI 側再検証で Hard Error またはロック違反を検知 → `422 Unprocessable Entity`（診断詳細付き）で拒否。
    - 全検査通過時のみ `WAITING_FOR_APPROVAL` へ登録し、`DomainEvent::AiStateChanged` で差分プレビューを自動表示する。

#### ② 外部起動時のハイブリッド動作・常駐ライフサイクル（`hap-mcp --project <path.hap-savefile>`）
1. `hap-mcp` 起動時、`ipc-session.json` が存在し PID 生存＋`GET /v1/health` 応答（かつ `project_id` / パス一致、または `--attach-gui` 指定）していれば **IPC モード** として動作し、`submit_draft_for_approval` で GUI の `POST /v1/proposals` へ送信する。
2. GUI 未起動・受け入れトグル OFF・別プロジェクト指定時は **ファイルフォールバックモード** として動作し、元の `<name>.hap-savefile` は読み取り専用として絶対に上書きせず、`<name>.pending-proposal.json`（既定）または `--output-draft` 指定時の別名 `.hap-savefile` を原子的書き込みで出力する。
   - **`.pending-proposal.json` の GUI 側読込契約（未認証経路の厳格検証）**: `#[serde(deny_unknown_fields)]` の厳格スキーマ検証・`project_id` 照合・`base_revision` 照合・および **GUI 側 `hap-app-api` による `dry_run`＋ロック保護＋`hap-validator` 完全再検証** をすべて通過した場合のみ `WAITING_FOR_APPROVAL` へ読み込む。
3. **長時間常駐プロセスでの再同期・リセット**:
   - Mode 2 の外部クライアント（Claude Code / Antigravity 等）は `hap-mcp` を長時間常駐させて複数回の設計セッションを行う。そのため `submit_draft_for_approval` 成功後に自動で次セッション待機状態へ遷移し、次回の `get_project_context` または `reset_draft` 呼び出し時に `DraftWorkspace`（`steps_used`・`mode`・`best_valid_draft`）をリセットして GUI IPC（または元ファイル）から最新の `ProjectDocument`・`revision` を再同期する。
4. AI 設定画面で外部 MCP 連携を ON にした際、Antigravity / Claude Code 等へそのまま貼り付けられる接続コマンド例（`hap-mcp --attach-gui` / `hap-mcp --project "<path>"`）を表示する。

---

## 8. 実装フェーズ計画（1 本の実装 PR `app/mcp-and-draft-tool-engine` 内での段階コミット）

1. **Phase 8-1（検証ポリシー＆救済）**:
   - `hap-validator`: `PLAN-002` の 2 段階しきい値（`max_hallway_ratio_percent` Warning / `hard_max_hallway_ratio_percent` Error、実室内面積 `< 54.0 m²` 小面積 2F 補正、2F 廊下 vs 最大居室 `1.0x`/`1.5x` 2 段階、スコア減点 `-8`/`-12`/`-15`）および 5.1 の Hard/Soft 整理。
   - `hap-ai`: `best_valid_draft` 保持と打ち切り時の明示的警告付き承認フォールバック。
   - 再現回帰テスト: `Untitled Project.hap-savefile` と同条件（2F 廊下 22.8%）で白紙終了せず承認プレビューへ到達することを検証。
2. **Phase 8-2（`DraftToolEngine` ＆ BYOK マルチターンループ）**:
   - `hap-ai`: `DraftWorkspace`（`DraftMode` 排他管理）、`DraftToolEngine`（全 15 ツール）、`reassign_draft_cells` / `resize_draft_room` / `adjust_draft_opening` / `adjust_draft_stair` / `reset_draft`、`AiSettings.max_tool_steps`（3..=20 既定 10）と `external_mcp_enabled`（既定 false）。
   - `execute_detached_ai` / `execute_detached_ai_with_activities` をフラットツールループ＋リアルタイム `AiActivityEvent` 配信へ刷新。
   - `frontend`: AI 設定画面へ `max_tool_steps` 入力と外部 MCP オプトイントグル追加、`AiDiffPreviewCard` の警告表示強化。
3. **Phase 8-3（`crates/hap-mcp` Mode 1：アプリ内蔵 CLI MCP 接続）**:
   - `crates/hap-mcp` 新規作成（MCP JSON-RPC 2.0 stdio サーバー、原子的 `session-outcome.json` 書き出し＆終端凍結）。
   - `agy` 等 CLI プロバイダの一時設定による動的 MCP 接続＋`activity-events.jsonl` リアルタイム中継＋未対応時 007 テキストエンベロープ自動フォールバック。
4. **Phase 8-4（Mode 2：Loopback IPC ＋ ファイルフォールバック）**:
   - `hap-app-api` / `hap-tauri`: オプトイン Loopback HTTP IPC サーバー（Bearer 認証・`Host`/`Origin`/ボディ上限防御・`ipc-session.json` stale 検知・GUI 側決定論再検証・`409 Conflict` 競合制御）＋ `.pending-proposal.json` 厳格読込対応。
   - `hap-mcp`: `--attach-gui` / `--project` ハイブリッド起動・常駐再同期リセット・元ファイル不変保証。
5. **Phase 8-5（総合検証）**:
   - 全クレート `cargo test` / `cargo clippy -- -D warnings` / `cargo fmt --check`、フロントエンド `typecheck` / `lint` / `test` / `build`、2 層 Evals 回帰確認。

---

## 9. テスト・セキュリティ検証計画

- **検証緩和＆救済テスト（`hap-validator` / `hap-ai`）**:
  - 2F 廊下比率 `22.8%`（実室内面積 `< 54.0 m²` の部分二階）→ `PLAN-002` は `Warning`（`-8` 点）、Hard Error 0 件。
  - 廊下比率 `35.0%` および 2F 廊下が最大居室 `1.6x` → `PLAN-002` は `Error`（`-15` 点）で確実拒否。
  - 孤立部屋（`PLAN-003`）・階段干渉（`STRUCT-003` / `STAIR-002`）・玄関/扉欠落（`CIRC-001` / `CIRC-003`）・ロック違反 → 引き続き `Error` で厳格拒否。
- **局所修正ツール＆状態機械テスト（`hap-ai`）**:
  - `apply_draft_blueprint` → `PLAN-002` 発生 → `reassign_draft_cells` 1 手で 2 マスを納戸へ移譲 → 他室・階段・建具が壊れず `0 Error / 0 Warning` になることを決定論検証。
  - `reassign_draft_cells` へ他室セル混入・0 セル化を渡した場合の Fail-Closed 拒否。
  - `BlueprintGrid` と `IncrementalPatch` 混在時の Fail-Closed 拒否および `reset_draft` 後の正常切替。
  - `submit_draft_for_approval` が現在下書きに Hard Error がある状態で過去 `best_valid_draft` へ暗黙すり替えしないこと、および上限打ち切り時のみ明示注記付きで救済すること。
  - `max_tool_steps = 3`（下限）でも Read/計画＋生成＋局所修正 2 回＋提出が完了できること。
- **MCP ＆ IPC セキュリティテスト（`hap-mcp` / `hap-app-api`）**:
  - stdio JSON-RPC `initialize` / `tools/list` / `tools/call` ラウンドトリップ、終端ツール後の状態凍結、Mode 2 常駐再同期。
  - Bearer トークン不正・欠落（`401`）、不正 `Host` ヘッダ（`403`）、`Origin` ヘッダ付与（`403`）、4 MiB 超ボディ（`413`）の拒否。
  - 外部 `POST /v1/proposals` や `.pending-proposal.json` にロック違反・Hard Error・改ざん `ValidationReport` を混ぜても GUI 側再検証で `422` 拒否されること。
  - `base_revision` 不一致（TOCTOU）および既存 `WAITING_FOR_APPROVAL` 存在時に `409 Conflict` で拒否され既存提案が上書きされないこと。
  - 外部 MCP トグル OFF 時に Loopback IPC が起動せず `ipc-session.json` も生成されないこと、stale `ipc-session.json` の安全な上書き復旧。
  - ファイルフォールバック時に元の `.hap-savefile` の SHA-256 が 1 バイトも変化しないこと、MCP 一時ファイルへ API キーが一切含まれないこと。
