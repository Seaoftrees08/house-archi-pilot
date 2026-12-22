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

## 2. Stage 1：敷地読み・面積バジェット計算（`calculate_area_budget`）

### 2.1 Rust による接道面・主採光面の正本算出（AI 自己申告禁止）
AI が方位や接道を誤認するのを防ぐため、`crates/hap-ai/src/budget.rs`（新設）が `doc.site` から以下を決定論算出する：

1. **接道面（`approach_sides: Vec<CardinalSide>`）**:
   - `doc.site.road_edges` の各辺の中点・外向き法線ベクトルと `doc.site.north_azimuth_deg` の内積から、接道している主方位（`North | South | East | West`）と接道幅員を算出する。`road_edges` が空の場合は `South` を仮定し注記する。
2. **主採光面（`primary_daylight_side: CardinalSide`）**:
   - `doc.site.north_azimuth_deg` の逆ベクトル（真南方向）に最も近い建物辺方位を自動算出する。
3. **敷地内最大許容グリッド（`max_building_grid: (u16, u16)`）**:
   - `site.boundary` の最大内接軸平行矩形と `regulations.building_coverage_limit_percent` / `floor_area_ratio_limit_percent` から、1F に収まる最大 `(cols, rows)` と上限建築面積・上限延床面積を厳密計算する。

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

### 3.2 Stage 2 の Rust 決定論チェック（違反時は最大 2 回リトライ）
1. **接道整合**: `entrance_side` が Stage 1 で Rust 算出した `approach_sides` に含まれているか（不一致時は理由提示・修正指示）。
2. **上下階ボリューム整合**: `2F cols <= 1F cols` かつ `2F rows <= 1F rows`、かつ Stage 1 の各階所要室合計に対し「余剰マス比率が廊下上限（既定 20%）を超過しないか」を事前チェック。
3. **階段コア位置**: 2 階建て以上で `stair_region` が未指定なら `Error`；2F 居室が 3 室以上あり階段が四隅（`NorthWest` 等）の場合は「中央寄り（`Center`/`North`/`East`/`West`）へ寄せると 2F 廊下を短縮可能」と改善フィードバック。
4. **ハブ接続宣言**: 2F の居室群が `hallway_hub_connected_rooms` に列挙されているか確認。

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

### 4.2 ロック要素共存とフォールバック境界条件（逆コンパイラ非採用）
1. **`BlueprintScope::FloorOnly { floor_id }`**:
   - 対象 `floor_id` がロック済み、または対象階内にロック要素が 1 つでも含まれる場合：
     - ロック要素の全頂点・端点が `cell_mm` 格子上にある場合のみ、該当セルを「予約済み固定領域」として保護（新規部屋が重なればコンパイルエラー）。
     - **非グリッド座標のロック要素が含まれる場合**は、`BlueprintCompileError::NonGridLockedElement` を返し、オーケストレータへ「`propose_layout_patch`（`IncrementalPatch` プロファイル）へフォールバック」を指示する。
   - 対象外の階（例：1F）の既存要素には一切 `PatchOp` を発行しない（UUID・手動編集・ロックを 100% 保持）。
2. **`BlueprintScope::FullBuilding`**:
   - いずれかの階にロック要素がある場合は `FullBuilding` を拒否し、未ロック階を対象とした `FloorOnly` または `propose_layout_patch` を促す明確なエラーを返す。

### 4.3 Rust 決定論コンパイルパイプライン（7 ステップ）

1. **セルラスタライズ＆重複・連結チェック**:
   - 各 `BlueprintRoom.rects` を `(gx, gy)` グリッドへ展開。同一セルへ 2 部屋以上が重なれば即エラー（衝突セル座標を `!` マークで報告）。
   - 各 `room.key` のセル集合が 4 近傍で単一連結か検査（非連結なら `PLAN-004` 即エラー）。
   - `BlueprintStair.rect` について、上階 `to_floor_index` に自動で `void` 部屋（`is_void: true, kind: RoomKind::Void`）を 0mm 一致で割り当て、既存の通常部屋と重なれば即エラー。
2. **CCW 外周ポリゴン境界トレース**:
   - 各部屋の占有セル集合の境界有向辺（内部側が左になる向き）を抽出し、同一直線上の連続辺をマージして単純 CCW ポリゴン（`Vec<Point2>`）を決定論生成する。
   - 内部に穴（ドーナツ状部屋）が生じる場合はコンパイルエラーとして報告する。
3. **重複なし外壁／間仕切り壁自動生成 ＋ 耐力壁判定**:
   - グリッドの全セル境界辺を列挙し、「片側が屋外・片側が部屋」→ `WallRole::Exterior`、「両側が異なる部屋」→ `WallRole::InteriorPartition` として、同一直線上の同属性連続区間を結合し壁 1 本へまとめる（重複壁・壁抜けゼロ保証）。
   - 上階（`floor_index >= 2`）の壁は、下階に同一線分を被覆する壁が存在する場合に `is_load_bearing: true`、下階に壁がない間仕切り壁は `is_load_bearing: false` を自動付与する。外壁（片持ちバルコニー除く）は必ず 1F 外壁直上であることを検証する。
4. **階段乗降クリアランス検証**:
   - `BlueprintStair` の `entry_side_1f`（下階）および `exit_side_2f`（上階）に接するセル境界にソリッド壁を置かず開放（または通行可能部屋と接続）し、隣接部屋が `Hallway | Living | Entrance | Other` であることを検証する（外壁や浴室等に塞がれていれば `STRUCT-003` エラー）。
5. **ドア隅寄せ自動配置（家具配置性最大化 ＋ `OPEN-004` 自動回避）**:
   - `BlueprintDoor { from, to, prefer }` に対し、`from` と `to` が共有する壁セグメント群を抽出する（共有壁がなければ即 `PLAN-003` エラー＋隣接候補提示）。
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
| `T-19B-11` | `compiler` | `FloorOnly` で 2F のみ再設計した際、1F の全 UUID・ロック・手動微調整が 1 ビットも変わらない |
| `T-19B-12` | `compiler` | 非グリッド座標のロック要素がある階への Blueprint コンパイルは `NonGridLockedElement` で拒否され安全にフォールバック可能 |
| `T-19B-13` | `compiler` | コンパイル失敗時に `?` 空きマス・`!` 衝突・実測畳数・隣接部屋候補を含む ASCII グリッドが生成される |
| `T-19B-14` | `orchestrator` | モック LLM による 3 ステージ完走（初回 `PLAN-002` 失敗 → 1 回目リトライ修正 → `BlueprintFull` 合格 → `WaitingForApproval`） |
| `T-19B-15` | `orchestrator` | 同一 `PLAN-001` 違反が 2 回連続したら即 `Escalated` で打ち切られる（有界ループ保証） |
