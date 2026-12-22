# 03. 3 ステージ設計パイプライン・計算ツール・非対称 Blueprint コンパイラ詳細設計（Phase 1.5a-1 後半）

本書は、AI を「考える・判断する」役割に専念させ、面積計算・方位算出・ポリゴン/壁/建具/階段の生成と検証を 100% Rust Core で決定論実行する **3 ステージパイプライン（Stage 1〜3）** の型契約・アルゴリズム・エラーフィードバック仕様を定める。

---

## 1. グリッド座標系と既存 `ModuleGrid` 連動

- **ピッチ正本**: `base_pitch_mm = doc.building.module_grid.pitch_mm().0`（`Shaku910` → `910mm`、`Meter1000` → `1000mm`、`Custom(p)` → `p`）。910mm のハードコードを禁止する。
- **細分化係数 `subdivision`**:
  - Blueprint の型自体に `pub subdivision: u8`（許可値 `1 | 2`、既定 `1`）を持たせる。
  - セル 1 辺の実長：`cell_mm = base_pitch_mm / (subdivision as i64)`（`Shaku910` かつ `subdivision=1` なら `910mm`、将来 `subdivision=2` で `455mm` へ非破壊拡張可能）。※ Phase 1.5a-1 のデフォルトは `subdivision = 1`。
- **座標変換（グリッド → 建物ローカル mm）**:
  - 原点オフセット `(origin_x_mm, origin_y_mm)` に対し、グリッドセル `(gx, gy)` は `[origin_x_mm + gx * cell_mm, origin_x_mm + (gx + 1) * cell_mm] × [origin_y_mm + gy * cell_mm, origin_y_mm + (gy + 1) * cell_mm]` へ写像する（`+X` 東、`+Y` 北の右手系を維持）。
  - 畳数換算：`cell_area_m2 = (cell_mm as f64 / 1000.0).powi(2)`、`tatami = area_m2 / 1.6562`（910mm 時は `1 マス = 0.8281m² = 0.5 畳 = 0.25 坪`）。

---

## 1.5 LLM プロバイダ層・汎用ツール契約・3 ステージ駆動方式

現行 `LlmResponse`（`crates/hap-ai/src/lib.rs:372-382`）は旧 3 ツール固定フィールド、全 5 プロバイダ（`anthropic` / `gemini` / `openai_compat` / `agy` / `cli`）はツール定義ハードコードとなっている。新規 5 ツールを安全に扱うため、以下の汎用契約へ刷新する。

### 1.5.1 `LlmRequest` / `LlmResponse` 汎用ツール契約
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AiToolMode {
    /// 初回ターン：ask_user_questions / calculate_area_budget / propose_layout_patch / (1.5b) propose_design_brief および通常テキスト応答を許可。
    #[default]
    DesignRouter,
    /// Stage 2 専用：plan_architectural_zoning のみ許可。
    Stage2Zoning,
    /// Stage 3 専用：compile_floorplan_blueprint のみ許可。
    Stage3Blueprint,
    /// 部分修正・ロック回避フォールバック専用：propose_layout_patch のみ許可。
    IncrementalPatchOnly,
    /// Phase 1.5b 別 AI レビュー専用：review_floorplan のみ許可（Read-Only）。
    ReviewerReadOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlmToolCall {
    pub name: String,
    pub arguments_json: String,
}
```
- `LlmRequest` へ `#[serde(default)] pub tool_mode: AiToolMode` を追加する。
- `LlmResponse` へ `#[serde(default)] pub tool_calls: Vec<LlmToolCall>` および `#[serde(default)] pub thinking_summary: Option<String>` を追加する（既存 `raw_tool_json` / `raw_questions_json` / `raw_plan_json` は既存テスト後方互換のため `tool_calls` 空時のフォールバックとして 1.5a-1 中のみ残し、`raw_plan_json` は 1.5a-2 で廃止する）。
- **全 5 プロバイダ実装方針**:
  - `anthropic.rs` / `gemini.rs` / `openai_compat.rs`: `req.tool_mode` に応じた許可ツール定義のみを `tools` 配列へ動的注入し、返却された tool_use / functionCall を `LlmResponse.tool_calls` へ格納する。
  - `agy.rs` / `cli.rs`（テキスト JSON 契約）: プロンプトへ `tool_mode` で許可されたツール名と `{"tool": "<name>", "args": {...}}` エンベロープ仕様を注入し、共通パーサで `LlmToolCall` へ正規化する（`"args"` / `"arguments"` の両方および従来の直接 `{"patches": ...}` 形式を後方互換デコード）。

### 1.5.2 経路ルーティングと Rust 主導ステートマシン
1. **初回ターン（`AiToolMode::DesignRouter`）**:
   - Rust が現在ドキュメント状態（`is_empty_floorplan: bool`、既存階数、ロック一覧）を `context_json` へ注入して LLM を呼ぶ。
   - 振り分け基準：
     - **新規間取り生成・全面作り直し・未ロック特定階の丸ごと再設計** → LLM が `calculate_area_budget` を選択（空図面時はシステムプロンプトで最優先指示）。
     - **要件不足の確認** → `ask_user_questions`。
     - **既存図面の部分修正（窓追加・壁移動・部屋名変更・ロック階の部分編集）** → `propose_layout_patch`（`ValidationProfile::IncrementalPatch`）。
     - **相談・質問のみ** → 通常テキスト応答（モデル変更なし）。
2. **Stage 1 → Stage 2 → Stage 3（Rust オーケストレータ主導のステートマシン）**:
   - LLM が `calculate_area_budget` を呼んだら、Rust が即座に `AreaBudgetReport` を決定論計算し、**オーケストレータが自動で `AiToolMode::Stage2Zoning` リクエストを発行**する（失敗時最大 2 回リトライ）。
   - Stage 2 の `ZoningPlan` が Rust 検証を通過したら、**オーケストレータが自動で `AiToolMode::Stage3Blueprint` リクエストを発行**する（失敗時最大 2 回リトライ）。
3. **総呼び出し上限・タイムアウト安全策**:
   - 1 ランあたりの総 LLM 呼び出し上限を **`MAX_TOTAL_LLM_CALLS = 8`**（初回 1 + Stage 2 最大 3 + Stage 3 最大 3 + 余裕 1）とし、各呼び出しの `timeout_secs` とセッション単位のキャンセル信号（`cancel_rx`）を毎ターン確認して無限待ち・課金爆発を防ぐ。

---

## 2. Stage 1：敷地読み・面積バジェット計算（`calculate_area_budget`）

### 2.1 Rust による接道面・主採光面・高さ制限の正本算出（AI 自己申告禁止）
AI が方位や接道を誤認するのを防ぐため、`crates/hap-ai/src/budget.rs`（新設）が `doc.site` から以下を決定論算出する：

1. **接道面（`approach_sides: Vec<CardinalSide>`）**:
   - `doc.site.road_edges` の各辺の中点・外向き法線ベクトルと `doc.site.north_azimuth_deg` の内積から、接道している主方位（`North | South | East | West`）と接道幅員を算出する。`road_edges` が空の場合は `South` を仮定し注記する。
2. **主採光面（`primary_daylight_side: CardinalSide`）**:
   - `doc.site.north_azimuth_deg` の逆ベクトル（真南方向）に最も近い建物辺方位を自動算出する。
3. **敷地内最大許容グリッド（`max_building_grid: (u16, u16)`）および絶対高さ確認**:
   - `site.boundary` の最大内接軸平行矩形と `regulations.building_coverage_limit_percent` / `floor_area_ratio_limit_percent` から、1F に収まる最大 `(cols, rows)` と上限建築面積・上限延床面積を厳密計算する。
   - **`regulations.max_height` の事前チェック**: 標準階高（`2900mm × target_floors`＋標準屋根立ち上がり目安）が `max_height` を超える場合は `height_limit_warning` として報告し、低勾配屋根（`Flat` / 緩勾配）または階数調整を案内する。
   - **北側斜線（`north_slant`）の位置づけ**: 詳細な 3D 屋根断面・北側離隔逆算は Stage 1 計算対象外（Non-Goal）とし、Stage 3 コンパイル後の `hap-validator`（`SITE-005`）で最終検証する。

### 2.2 ツール入出力スキーマ（`#[serde(deny_unknown_fields)]`）

```rust
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoomBudgetRequest {
    pub name: String,
    pub kind: RoomKind,
    pub floor_index: i32,
    pub desired_tatami: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CalculateAreaBudgetArgs {
    pub target_floors: u8,                     // 1 or 2 (or 3)
    pub target_total_tsubo: Option<f64>,       // 目標延床坪数
    #[serde(default = "default_subdivision")]
    pub subdivision: u8,                       // 1 (既定) | 2
    pub desired_rooms: Vec<RoomBudgetRequest>,
}
```

**Rust 出力（`AreaBudgetReport`）**:
- `derived_site`: `approach_sides`, `primary_daylight_side`, `site_area_m2`, `max_building_area_m2`, `max_total_floor_area_m2`, `cell_mm`
- `floor_budgets: Vec<FloorBudget>`: 階ごとに以下を厳密計算：
  - 各希望室の必要セル数（`Bathroom` 最小 4 マス〔`2×2P`〕、`Toilet` 最小 2 マス〔`1×2P`〕、`Stair` 最小 4 マス〔`1×4P` or `2×2P`〕を自動反映）
  - 推奨収納セル数（10〜15% 目安）・廊下上限セル数（`max_hallway_ratio_percent`% 以内）
  - **推奨外形グリッド候補**（例：総二階 `10×8` vs 部分二階 `1F: 10×8, 2F: 8×7`）
  - **過不足マス数とアドバイス**：
    - 例：「2F は居室＋収納＋階段で 42 マス。総二階 80 マスだと残り 38 マス（47.5%）が余るため、**2F を部分二階（8×7=56 マス）へ縮小する** か、**外周を屋外 `.`（バルコニー/吹抜）へ凹ませる** か、大型収納/書斎を追加してください」

---

## 3. Stage 2：骨格コア＆ゾーニング宣言（`plan_architectural_zoning`）

### 3.1 LLM 出力スキーマ（単一案フラット構造・複数案ラッパー非採用）
LLM のパース失敗・トークン浪費を防ぐため、LLM が返す型は **単一案のフラット構造 `ZoningPlan`** とする。将来の複数案比較には Rust 側の保持ラッパー `pub struct ZoningPlanSet { pub plans: Vec<ZoningPlan>, pub selected_index: usize }` で備える。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CardinalSide { North, South, East, West }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ZoneRegion {
    NorthWest, North, NorthEast,
    West, Center, East,
    SouthWest, South, SouthEast,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorVolumePlan {
    pub floor_index: i32,
    pub cols: u16,
    pub rows: u16,
    pub is_partial_upper_floor: bool,
    pub hallway_hub_connected_rooms: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoningPlan {
    pub entrance_side: CardinalSide,
    pub daylight_rooms_side: CardinalSide,
    pub stair_region: Option<ZoneRegion>,
    pub wet_zone_region: ZoneRegion,
    pub floor_volumes: Vec<FloorVolumePlan>,
    pub acoustic_buffer_strategy: String,
    pub rationale: String,
}
```

### 3.2 Stage 2 の Rust 決定論チェック（違反時は最大 2 回リトライ）および Stage 3 との結合強度
1. **接道整合**: `entrance_side` が Stage 1 で Rust 算出した `approach_sides` に含まれているか（不一致時は理由提示・修正指示）。
2. **上下階ボリューム整合**: `2F cols <= 1F cols` かつ `2F rows <= 1F rows`、かつ Stage 1 の各階所要室合計に対し「余剰マス比率が廊下上限（既定 20%）を超過しないか」を事前チェック。部分二階の場合は 2F 外壁直下率が `>= 50%` となるよう 1F 外周 2 辺以上へ寄せる配置をガイドする。
3. **階段コア位置**: 2 階建て以上で `stair_region` が未指定なら `Error`；2F 居室が 3 室以上あり階段が四隅（`NorthWest` 等）の場合は「中央寄り（`Center`/`North`/`East`/`West`）へ寄せると 2F 廊下を短縮可能」と改善フィードバック。
4. **ハブ接続宣言**: 2F の居室群が `hallway_hub_connected_rooms` に列挙されているか確認。
5. **Stage 2 → Stage 3 の結合強度**: Stage 3 コンパイル時、Rust は確定済み `ZoningPlan` のうち **ハード整合項目（各階グリッド外形が `floor_volumes` の `(cols, rows)` 上限以内であること、および 1F 玄関ドアが `entrance_side` 側の外壁へ配置されていること）を決定論検証** する。定性方針（`acoustic_buffer_strategy` 等）はプロンプト参照＋`PLAN-005C` で評価する。

---

## 4. Stage 3：非対称 Blueprint コンパイラ（`compile_floorplan_blueprint`）

`crates/hap-ai/src/blueprint.rs` および `crates/hap-ai/src/blueprint_compiler.rs`（新設）として実装する。

### 4.1 入力スキーマ（AI → Rust：矩形プリミティブ列＋階段＋トポロジー宣言）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum BlueprintScope {
    /// 建物全体の新規生成・全面再設計（ロック要素がない前提、またはロック領域予約内）。
    FullBuilding,
    /// 指定階（未ロック）のみの丸ごと作り直し（他階は一切変更しない）。
    FloorOnly { floor_id: FloorId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridRect {
    pub x: u16, // 左下セル X (0-indexed)
    pub y: u16, // 左下セル Y (0-indexed)
    pub w: u16, // 幅（セル数 >= 1）
    pub h: u16, // 奥行（セル数 >= 1）
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintRoom {
    pub key: String,                     // 短縮キー（例: "LD", "HL", "B1"）
    pub name: String,                    // 表示名（例: "LDK", "2階ホール"）
    pub kind: RoomKind,
    pub rects: Vec<GridRect>,            // 1〜2 個の矩形和集合を推奨（最大 4）
    #[serde(default)]
    pub ceiling_height_override: Option<Mm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintStair {
    pub rect: GridRect,
    pub kind: StairKind,                 // 既存 enum: straight | l_shaped | u_shaped
    pub from_floor_index: i32,
    pub to_floor_index: i32,
    pub entry_side_1f: CardinalSide,     // 下階上がり口が面する辺
    pub exit_side_2f: CardinalSide,      // 上階上がり切り口が面する辺
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DoorPreference { Hinged, Sliding, Double, OpenPassage }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintDoor {
    pub from: String,                    // room.key または "EXTERIOR"（玄関ドア等）
    pub to: String,                      // room.key
    #[serde(default = "default_door_pref")]
    pub prefer: DoorPreference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WindowStyle { SweepWindow, StandardWindow, HighSideWindow, SmallWindow }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintWindow {
    pub room: String,                    // room.key
    pub side: CardinalSide,
    #[serde(default = "default_window_style")]
    pub style: WindowStyle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintFloor {
    pub floor_index: i32,
    pub name: String,
    pub rooms: Vec<BlueprintRoom>,
    pub doors: Vec<BlueprintDoor>,
    #[serde(default)]
    pub windows: Vec<BlueprintWindow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompileFloorplanBlueprintArgs {
    pub scope: BlueprintScope,
    #[serde(default = "default_subdivision")]
    pub subdivision: u8,                 // 1 | 2
    pub grid_cols: u16,
    pub grid_rows: u16,
    pub floors: Vec<BlueprintFloor>,
    #[serde(default)]
    pub stairs: Vec<BlueprintStair>,
    #[serde(default)]
    pub roof_kind: Option<RoofKind>,
    pub idempotency_key: String,
    pub rationale: String,
}
```

### 4.2 ロック要素共存とフォールバック境界条件（案 A：`check_ai_locks` 衝突回避＆逆コンパイラ非採用）
実コード `crates/hap-engine/src/lib.rs:483-504` の `check_ai_locks` は、ロック済み部屋の境界に接する `PatchOp::AddWall` を `LOCK-001` として拒否する仕様である。この仕様と完全に整合させるため、ロック共存の境界条件を以下のとおり明確に割り切る：

1. **`BlueprintScope::FloorOnly { floor_id }`**:
   - **対象階自体および対象階内の全要素が未ロックであること**を前提とする（1F がロック済みで 2F が未ロックのケース `E-05` を 100% 満たす）。
   - 対象階内にロック要素が 1 件でも含まれる場合は `BlueprintCompileError::FloorContainsLockedElement` を返し、オーケストレータが **`AiToolMode::IncrementalPatchOnly`（`propose_layout_patch` + `ValidationProfile::IncrementalPatch`）へ安全にフォールバック** する。
   - 対象外の階（例：1F）の既存要素には一切 `PatchOp` を発行しない（UUID・手動編集・ロック・既存通し柱を 100% 保持）。
2. **`BlueprintScope::FullBuilding`**:
   - いずれかの階（または敷地/屋根）にロック要素がある場合は `BlueprintCompileError::DocumentContainsLockedElement` で拒否し、未ロック階を対象とした `FloorOnly` または `propose_layout_patch` へ誘導する。

### 4.3 コンパイル時の決定論パラメータ・置換順序仕様

1. **グリッド原点 `(origin_x_mm, origin_y_mm)`**:
   - `FullBuilding`: **`(0, 0)` 固定**。
   - `FloorOnly { floor_id }`: 隣接下階（例：2F 再設計時は 1F）の既存部屋・壁の最小 `(min_x, min_y)` を `cell_mm` 境界へ合わせた座標（通常 `(0, 0)`）を自動採用し、下階グリッドと 0mm 一致させる。
2. **1F 階段のセル占有モデル（統一仕様）**:
   - 1F（`from_floor_index`）において **`BlueprintStair.rect` はどの `BlueprintRoom.rects` とも重複しない独立セル** として宣言する（重複時はコンパイルエラー）。
   - コンパイラは 1F には `Stair` のみ生成（1F 階段用 `Room` は生成しない）し、2F（`to_floor_index`）には `BlueprintStair.rect` と 0mm 一致の `Room { is_void: true, kind: RoomKind::Void, name: "階段吹抜" }` を自動生成する。
   - `02` §4.1 の `FloorGridAnalysis` およびステップ 3 の壁生成は「1F `stair.footprint` の占有セル＝内部占有セル」として扱うため、`PLAN-001` 空白誤検知・外壁誤生成は一切起きない。
3. **既存要素の置換・`PatchOp` 発行順序（`starter_project` 互換・`HAP-MODEL-119` 準拠）**:
   - `FullBuilding` 時、既存 1F の `FloorId` は再利用し（`active_floor_id` 破損防止）、余剰階のみ削除・不足階は `floor_index` 昇順で追加する。
   - `PatchOp` 発行順序は必ず以下で固定する：
     `RemoveOpening` → `RemoveStair` → `RemoveColumn` → `RemoveWall` → `RemoveRoom` → 余剰 `RemoveFloor`（`floor_index` 降順） → 新規 `AddFloor`（`floor_index` 昇順：`HAP-MODEL-119`） → `AddRoom` → `AddWall` → `AddStair` → `AddOpening` → `UpdateRoof`。
4. **モデル必須値の既定算出式（`crates/hap-model/src/invariants.rs` 準拠）**:
   - `Floor`: 新規階は `floor_height = Mm(2900)`, `default_ceiling_height = Mm(2400)`, `fl_elevation = Mm((floor_index - 1) as i64 * 2900)`（既存階再利用時は既存の階高・FL を維持）。
   - `Wall`: `Exterior` 厚 `Mm(150)`、`InteriorPartition` 厚 `Mm(120)`、`height = floor.floor_height`。
   - `Stair`: `width = Mm(rect_short_mm.min(910).max(750))`、`step_count = 14`、`riser_height = Mm((floor_height.0 / 14).max(180))`、`tread_depth = Mm(220)`。
   - `Roof`: `roof_kind` 指定時、`RoofKind::Flat` は `pitch_ratio_tenths = 0`, `eaves_overhang = Mm(0)`, `roof_rise = 300mm`；`Gable | Hip | Shed` は `pitch_ratio_tenths = 40`（4 寸勾配）, `eaves_overhang = Mm(450)`, `roof_rise = (building_short_span_mm / 2) * 40 / 100` とし、`ridge_elevation = top_fl_elevation + top_floor_height + roof_rise`（`site.regulations.max_height` 設定時は超過しないよう勾配を自動調整）。
5. **柱（`Column`）の扱い**: Phase 1.5a-1 の Blueprint コンパイラでは柱の自動生成は **Non-Goal（対象外）** とし、手動配置または `propose_layout_patch` で扱う。

### 4.4 Rust 決定論コンパイルパイプライン（7 ステップ）

1. **セルラスタライズ＆重複・連結チェック**:
   - 各 `BlueprintRoom.rects` および 1F `BlueprintStair.rect` を `(gx, gy)` グリッドへ展開。同一セルへ 2 要素以上が重なれば即エラー（衝突セル座標を `!` マークで報告）。
   - 各 `room.key` のセル集合が 4 近傍で単一連結か検査（非連結なら `PLAN-004` 即エラー）。
   - `BlueprintStair.rect` について、上階 `to_floor_index` に自動で `void` 部屋（`is_void: true, kind: RoomKind::Void`）を 0mm 一致で割り当て、既存の通常部屋と重なれば即エラー。
   - Stage 2 `ZoningPlan` とのハード整合（各階 `(cols, rows)` 上限以内）を確認する。
2. **CCW 外周ポリゴン境界トレース**:
   - 各部屋の占有セル集合の境界有向辺（内部側が左になる向き）を抽出し、同一直線上の連続辺をマージして単純 CCW ポリゴン（`Vec<Point2>`）を決定論生成する。
   - 内部に穴（ドーナツ状部屋）が生じる場合はコンパイルエラーとして報告する。
3. **重複なし外壁／間仕切り壁自動生成 ＋ 耐力壁判定（バルコニー分離）**:
   - グリッドの全セル境界辺を列挙する。室内占有セル（`Balcony` 以外の部屋・1F 階段・2F `void`）と「屋外または `Balcony`」の境界辺 → `WallRole::Exterior`、異なる室内占有セル同士の境界辺 → `WallRole::InteriorPartition` とし、同一直線上の同属性連続区間を結合し壁 1 本へまとめる（重複壁・壁抜けゼロ保証）。
   - **`Balcony` の外側辺（屋外と接する辺）には通常の `WallRole::Exterior`（高さ 2900mm）を立てない**（バルコニーが密室化するのを防ぎ、`WALL-001` と完全整合）。
   - 上階（`floor_index >= 2`）の壁は、下階に同一線分を被覆する壁が存在する場合に `is_load_bearing: true`、下階に壁がない壁（部分二階の梁受け外壁や 2F 独自間仕切り）は `is_load_bearing: false` を自動付与する。
4. **階段乗降クリアランス検証（`entry_side_1f` / `exit_side_2f` 厳密照合）**:
   - `BlueprintStair` の `entry_side_1f`（下階）および `exit_side_2f`（上階）に接するセル境界にはソリッド壁を置かず開放し、隣接セルが通行可能部屋（`Hallway | Living | Entrance | Other`）であることを厳密検証する（屋外や浴室・収納等に塞がれていれば `STRUCT-003` エラー）。
5. **ドア隅寄せ自動配置（家具配置性最大化 ＋ `OPEN-004` 自動回避）**:
   - `BlueprintDoor { from, to, prefer }` に対し、`from` と `to` が共有する壁セグメント群を抽出する（共有壁がなければ即 `PLAN-003` エラー＋隣接候補提示）。`from == "EXTERIOR"` の玄関ドアについては Stage 2 `ZoningPlan.entrance_side` 側外壁を検証・優先選定する。
   - `prefer == OpenPassage` の場合は該当共有壁を撤去（開口接続）して終了。
   - 建具幅の標準値：玄関ドア `900mm`、居室/LDK `780mm`、トイレ/洗面/浴室/収納 `680〜730mm`（壁長に合わせて安全な標準幅を選定）。
   - **配置位置・勝手の決定論的候補探索順**:
     - **壁長 `>= width + 600mm`（余裕あり）**:
       1. 始点隅から `150〜300mm` 寄せ（丁番を隅側・壁沿いに開く `swing_side`/`swing_direction`）
       2. 終点隅から `150〜300mm` 寄せ（丁番を隅側・壁沿いに開く）
       3. 始点/終点隅寄せの逆開き
       4. 壁中央配置
       5. **`OpeningKind::SlidingDoor`（引き戸）へ自動フォールバック**（`slide_positive` / `slide_negative` の空きポケット側を自動選択）
     - **壁長 `< width + 600mm`（狭い壁）**:
       1. 最初から **壁中央配置** または **`SlidingDoor`（引き戸）** を探索
     - 各候補について `hap-geometry` の `door_sweep_geometry` で他壁・階段・既配置ドアとの `OPEN-004` 干渉を事前チェックし、**干渉ゼロで通る最優先候補を確定採用**する。全候補不可の場合のみ明確な配置エラーを返す。
6. **窓自動配置**:
   - `BlueprintWindow { room, side, style }` に対し、指定部屋の `side` 側外壁セグメントを選定し、標準幅・腰高（`SweepWindow`: 幅 `1650〜2560mm` / 高さ `2000mm` / `sill=0`、`StandardWindow`: 幅 `1650mm` / 高さ `1100mm` / `sill=900`、`HighSideWindow`: `sill=1800`、`SmallWindow`: 幅 `600mm`）を壁長に収まるよう自動配置する。
7. **`Vec<PatchOp>` 出力 ＋ `ValidationProfile::BlueprintFull` 厳格検証**:
   - すべての UUID v4 を Rust 側で発番し、`Vec<PatchOp>` を組み立てて `PatchEngine::dry_run_with_profile(&batch, ValidationProfile::BlueprintFull)` を実行する。
   - 1 件でも `Error` があれば適用せず、後述の **ラスタライズ ASCII グリッド＋構造化診断** を返却する。合格時のみ `AiWorkflowState::WaitingForApproval` へ遷移する。

---

## 5. Rust → AI フィードバック形式（ラスタライズ ASCII グリッド＋実測サマリ）

コンパイル失敗時および `FloorplanSummary`（次ターン用コンテキスト）において、Rust が以下の視覚＋定量フィードバックを生成する：

```text
[2F ASCII Grid (pitch=910mm, 10x7)]
  0  1  2  3  4  5  6  7  8  9
6 CL CL B1 B1 B1 B1 B2 B2 B2 B2
5 CL CL B1 B1 B1 B1 B2 B2 B2 B2
4 HL HL HL HL HL ST ST B2 B2 B2
3 HL HL HL HL HL ST ST  ?  ?  .
2 HL HL HL HL HL HL HL  ?  ?  .
...
[Room Metrics]
- B1 (子ども室1): 12 cells (6.0畳)
- B2 (子ども室2): 14 cells (7.0畳)
- HL (2階ホール): 17 cells (8.5畳, 26.6% > 上限20%!)
- ? (未割当空白): 4 cells [(7,2),(8,2),(7,3),(8,3)] 隣接候補=[ST, B2, HL] (外周接面あり→屋外`.`への縮小も可)
```

---

## 6. 有界自動修正ループ制御（全ステージ共通）

- Stage 2・Stage 3 の各ステージで、決定論的検証エラーが出た場合の自動修正は **最大 2 回リトライ（計 3 試行）** とする（[in-app-ai-architecture.md](../in-app-ai-architecture.md) §2 と完全統一）。
- さらに **同一の違反ルール ID 集合が 2 回連続で発生した場合は即打ち切り**（`Escalated`）とし、生診断と ASCII グリッドを添えて人間へ返す（[AGENTS.md](../../AGENTS.md) §3 遵守）。

---

## 7. Phase 1.5a-1（Blueprint / 3 ステージ）必須テストケース一覧

| ID | 対象 | 検証内容と期待結果 |
| :--- | :--- | :--- |
| `T-19B-01` | `budget` | `Site.road_edges` と `north_azimuth_deg`（0° / 90° / 180° / 270°）から接道方位・主採光方位が正確に自動算出される |
| `T-19B-02` | `budget` | 総二階では 2F 余剰が 40% 超になる要望に対し、部分二階候補と過不足マス数が正確に出力される |
| `T-19B-03` | `budget` | `ModuleGrid::Meter1000` 設定時に `cell_mm == 1000` で計算される（910mm ハードコードなし） |
| `T-19B-04` | `zoning` | 接道面と矛盾する `entrance_side`、2F が 1F より大きい `floor_volumes` が Stage 2 検査で拒否される |
| `T-19B-05` | `compiler` | L 字型 2 矩形結合部屋から単純 CCW ポリゴン・重複なし外壁/間仕切り壁が正確に生成される |
| `T-19B-06` | `compiler` | `BlueprintStair` から 1F 階段＋2F `void`（0mm 一致）が同時生成され、`entry_side_1f` / `exit_side_2f` の壁開放が保たれる |
| `T-19B-07` | `compiler` | 壁長 `>= ドア幅 + 600mm` の共有壁で、ドアが隅から `150〜300mm` 寄せ・壁沿い開きで配置される |
| `T-19B-08` | `compiler` | 隅寄せで他ドア・直交壁と `OPEN-004` 干渉する場合、逆端 → 中央 → `SlidingDoor` へ自動フォールバックして 0 エラーで収まる |
| `T-19B-09` | `compiler` | 余裕 `< 600mm` の狭い壁では隅寄せを試みず中央または引き戸が選ばれる |
| `T-19B-10` | `compiler` | 2F 壁の直下に 1F 壁がある区間のみ `is_load_bearing: true` が自動設定される |
| `T-19B-11` | `compiler` | `FloorOnly` で未ロック 2F のみ再設計した際、ロック済み 1F の全 UUID・ロック・手動微調整が 1 ビットも変わらない |
| `T-19B-12` | `compiler` | ロック要素を 1 件以上含む階への `FloorOnly` Blueprint コンパイルは `FloorContainsLockedElement` で拒否され `IncrementalPatchOnly`（`propose_layout_patch`）へ安全フォールバックする |
| `T-19B-13` | `compiler` | コンパイル失敗時に `?` 空きマス・`!` 衝突・実測畳数・隣接部屋候補を含む ASCII グリッドが生成される |
| `T-19B-14` | `orchestrator` | モック LLM による 3 ステージ完走（初回 `DesignRouter`→`calculate_area_budget`→`Stage2Zoning`→`Stage3Blueprint` 初回 `PLAN-002` 失敗 → 1 回目リトライ修正 → `BlueprintFull` 合格 → `WaitingForApproval`） |
| `T-19B-15` | `orchestrator` | 同一 `PLAN-001` 違反が 2 回連続したら即 `Escalated` で打ち切られる（有界ループ保証・総呼び出し上限 `<= 8`） |
