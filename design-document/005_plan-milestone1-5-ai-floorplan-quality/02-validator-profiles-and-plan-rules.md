# 02. 安全装置正本化・検証プロファイル・`WALL-*` / `PLAN-*` / `STRUCT` 強化設計（Phase 1.5a-1 前半）

本書は、[docs/draft.md](../../docs/draft.md) §2「プログラムによる安全装置（整合性チェック）」の抜け穴を完全に解消するため、`hap-validator` と `hap-engine` の決定論的検査基盤を正本化・強化する詳細仕様を定める。

---

## 1. 現状の欠陥と本設計で解消する範囲

1. `crates/hap-ai/src/lib.rs` 内の `check_ai_layout_quality`（Fail-Open・単発経路未実行・完全矩形外壁のみ）を **全面廃止** し、すべての品質ルールを **`crates/hap-validator` の正式 `Diagnostic`** として一元化する。
2. `ValidationProfile` を導入し、「Blueprint 一括生成での完全 Fail-Closed」と「手動編集中図面への部分修正（非退行チェック）＆既存単体テスト」を両立させる。
3. 既存ルールの抜け穴（`STRUCT-001` の外壁バイパス、`STRUCT-003` の階段乗降口未検査、外壁未閉合・重複壁・部屋貫通壁の未検査、廊下比率・設備最小形状・2F 居室オーバーハング未検査）を塞ぐ。

---

## 2. `ValidationProfile` と `hap-engine` 非退行判定

### 2.1 `ValidationConfig` 拡張（`crates/hap-validator/src/document.rs`）

```rust
/// 検証の有効ルール群・強度プロファイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ValidationProfile {
    /// 既存 Milestone 1 互換（SITE-* / ROOM-* / DIM-* / OPEN-* / 既存 STRUCT-* のみ。WALL-* / PLAN-* は未実行）。
    /// `ValidationConfig::default()` の既定値とし、既存テスト（`sample_two_story_house()` 等）の完全無破壊互換を保証する。
    #[default]
    CoreGeometryOnly,
    /// Blueprint 一括生成・階丸ごと再設計向け（幾何・構造強化・法規・WALL-*・PLAN-* ハード項目すべて Error＝Fail-Closed）。
    BlueprintFull,
    /// 既存図面への AI 部分修正向け（幾何・構造強化・法規・WALL-* は Error、PLAN-* は `PatchEngine` で前後比較し非退行のみ Error・既存残存違反は Warning）。
    IncrementalPatch,
    /// 人間の手動ドラフト編集・UI 診断一覧表示向け（WALL-*・PLAN-* を含む全診断を返却。適用ブロック可否は `ValidationMode` 側が制御）。
    HumanDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationConfig {
    pub upper_wall_alignment_tolerance: Mm,
    pub min_room_area_mm2: i128,
    #[serde(default)]
    pub profile: ValidationProfile,
    /// 階ごとの廊下・ホール面積比率上限（既定: 20 = 20%、1.5b の DesignBrief 連動で 15% 等へ厳格化）。
    #[serde(default = "default_max_hallway_ratio_percent")]
    pub max_hallway_ratio_percent: u8,
    /// 推奨収納率下限（既定: 10 = 10%、Warning 基準）。
    #[serde(default = "default_min_storage_ratio_percent")]
    pub min_storage_ratio_percent: u8,
}
```

#### `ValidationConfig` と `DesignBrief`（Phase 1.5b）のしきい値優先順
`validate_document(doc, config)` 実行時、`doc.design_brief` に基づく厳格しきい値（例：`StructureCost` 1〜2 位なら廊下上限 `15%`、`StorageFirst` 1〜2 位なら収納率 `14%`）と `config` の値は以下のように合成する（より安全・厳格側を採用）：
- `effective_max_hallway = config.max_hallway_ratio_percent.min(brief_hallway_limit)`
- `effective_min_storage = config.min_storage_ratio_percent.max(brief_storage_min)`

### 2.2 既存テスト互換・`ValidationMode` との責務分離・`PatchEngine` API 契約
1. **既存テスト互換（`T-19V-15` の確約）**:
   - `crates/hap-validator/tests/phase3_tests.rs:8` は `sample_two_story_house()` に対して `ValidationConfig::default()` で `report.diagnostics.is_empty()`（Error / Warning ともに 0 件）をアサートしている。
   - `ValidationConfig::default().profile == ValidationProfile::CoreGeometryOnly` とすることで、`validate_document(&doc, &ValidationConfig::default())` の既存挙動を 1 ビットも変えず、既存 `phase0`〜`phase18` 全テストの無破壊通過を保証する。
2. **`ValidationMode`（`hap-engine`）と `ValidationProfile`（`hap-validator`）の役割分担**:
   - **`ValidationMode::{Strict, Draft}`**: 「`Severity::Error` が 1 件以上あるときパッチ適用を拒否するか否か」のみを制御する（`ChangeSource::AiProposal` → 常に `Strict`、`ChangeSource::Human` → `Draft`）。
   - **`ValidationProfile`**: 「どの検査ルール群を実行し、どの強度で `Diagnostic` を生成するか」のみを制御する。
   - 両者は直交するため二重管理は起きない。`AppController` は UI 下部診断パネルの更新および人間編集時に `HumanDraft`、AI 部分修正時に `IncrementalPatch`、Blueprint コンパイル時に `BlueprintFull` を明示指定する。
3. **`PatchEngine` 公開 API シグネチャ（`PatchBatch` 型は不変のまま引数渡し）**:
   ```rust
   impl PatchEngine {
       pub fn dry_run_with_profile(
           &self,
           batch: &PatchBatch,
           profile: ValidationProfile,
       ) -> Result<ValidationReport, EngineError>;

       pub fn apply_with_profile(
           &mut self,
           batch: &PatchBatch,
           profile: ValidationProfile,
       ) -> Result<ApplyResult, EngineError>;
   }
   ```
   ※ 既存の `dry_run(&self, batch)` / `apply(&mut self, batch)` は内部的に `self.validation_config.profile` をそのまま渡すラッパーとして維持する。

### 2.3 `IncrementalPatch` における「PLAN-* 非退行（Non-Regression）」構造化メトリクス契約
`Diagnostic.message` の文字列パースを禁止し、`crates/hap-validator/src/plan_quality.rs` に以下の構造化解析 API を定義する：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorPlanMetrics {
    pub floor_id: FloorId,
    pub internal_void_subcells: usize,
    pub internal_void_area_mm2: i128,
    pub hallway_ratio_pct_x100: u32,
    pub hallway_exceeds_max_habitable: bool,
    pub unreachable_room_ids: BTreeSet<RoomId>,
    pub disconnected_room_ids: BTreeSet<RoomId>,
    pub hard_equipment_violations: BTreeSet<RoomId>,
    pub narrow_habitable_violations: BTreeSet<RoomId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanMetrics {
    pub floors: BTreeMap<FloorId, FloorPlanMetrics>,
}

pub fn analyze_plan_metrics(doc: &ProjectDocument, config: &ValidationConfig) -> PlanMetrics;
```

`ChangeSource::AiProposal` かつ `ValidationProfile::IncrementalPatch` の場合、`PatchEngine` は以下を実行する：
1. **変更前／変更後の構造化解析**: `before = analyze_plan_metrics(&self.document, &full_cfg)`、`after = analyze_plan_metrics(&staged, &full_cfg)`、および `after_report = validate_document(&staged, &full_cfg)` を算出する。
2. **非 PLAN ルール（`SITE-*`, `ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`, `WALL-*`）**: `after_report` に `Severity::Error` が 1 件でもあれば即座に `EngineError::ValidationFailed` で拒否する。
3. **`PLAN-*` ルールの非退行判定（構造化フィールド直接比較）**:
   - 各階ごとに以下いずれかに該当すれば「悪化（退行）」と判定し、該当 `PLAN-*` 診断を `Severity::Error` として拒否する：
     - `after.internal_void_area_mm2 > before.internal_void_area_mm2`（`PLAN-001` 悪化）
     - `after.hallway_ratio_pct_x100 > effective_max_hallway * 100` かつ `after.hallway_ratio_pct_x100 > before.hallway_ratio_pct_x100`（または `after.hallway_exceeds_max_habitable && !before.hallway_exceeds_max_habitable`）（`PLAN-002` 悪化）
     - `!after.unreachable_room_ids.is_subset(&before.unreachable_room_ids)`（新たに孤立した部屋が発生：`PLAN-003` 悪化、`OPEN-004` スキップ後も含む）
     - `!after.disconnected_room_ids.is_subset(&before.disconnected_room_ids)`（`PLAN-004` 悪化）
     - `!after.hard_equipment_violations.is_subset(&before.hard_equipment_violations)` または `!after.narrow_habitable_violations.is_subset(&before.narrow_habitable_violations)`（`PLAN-005A/B` 悪化）
   - **悪化していない既存残存の `PLAN-*` 違反**: `Severity::Warning` へ降格して `ValidationReport` へ残し、部分修正の適用自体は許可する。

---

## 3. 既存ルール強化（`STRUCT-001`, `STRUCT-003`）と新設 `WALL-*`

### 3.1 `STRUCT-001` 強化（2F オーバーハング厳格禁止 ＋ 実務的梁受け許容＆外壁直下率下限ガード）
- **対象ファイル**: `crates/hap-validator/src/document.rs`（`CoreGeometryOnly` 以外のプロファイルで強化チェックを有効化）
- **判定ルール（案 B：部分二階 `E-02` での 1F LDK 上梁受けを実務的に許容しつつ、宙ぶらりん・過大ズレを厳格遮断）**:
  1. **2F 床面オーバーハング検査（厳格）**:
     - 上階の各部屋 `room` について、下階の全部屋（吹抜含む）および下階階段ポリゴンの和集合に対する包含を検査する。
     - **`room.kind != RoomKind::Balcony`（居室・廊下・水回り・収納等）**: 下階投影領域から 1mm でもはみ出していれば **`Severity::Error`**（宙に浮いた 2F を完全禁止）。
     - **`room.kind == RoomKind::Balcony`**: 下階外周からの最大突出距離が **1 モジュール（`pitch_mm()`、例：910mm）以内** であれば **`Severity::Warning`**（日本の一般的な片持ちバルコニーを許容）、1 モジュール超は **`Severity::Error`**。
  2. **上階外壁の直下率チェック（部分二階での梁受け許容＋下限 50% ガード）**:
     - 上階の壁で `is_load_bearing == true` なのに下階壁直上にない場合は従来どおり **`Severity::Error`**。
     - 上階の `WallRole::Exterior`（片持ちバルコニー外周壁を除く）が **1F 投影領域内** にあるが下階壁直上にない場合（例：部分二階で 1F の広い LDK 上に梁受けで載る縮小側外壁）：
       - `is_load_bearing == false` であれば個別の壁としては **`Severity::Warning`＋直下率スコア減点** とする。
       - ただし、**当該上階の外壁総延長（片持ちバルコニー除く）に対する「下階壁直上にある外壁長の割合（外壁直下率）」が `50%` 未満** の場合は構造バランス破綻とみなし **`STRUCT-001`（`Severity::Error`）** とする。

### 3.2 `STRUCT-003` 強化（階段 1F 上がり口・2F 上がり切り口クリアランス：責務分離明記）
- **`hap-model::Stair` スキーマは変更しない**（`entry_side_1f` / `exit_side_2f` はモデルへ追加しない）。
- 責務を以下のとおり明確に分離する：
  - **`hap-validator`（`STRUCT-003`）**: `ProjectDocument` 幾何のみを用い、現行の「2F 吹抜 `void` 完全被覆＆居室床非衝突」に加え、`CoreGeometryOnly` 以外のプロファイルで **①1F `stair.footprint` の外周辺のうち幅 `>= 750mm` がソリッド壁で塞がれず通行可能部屋（`Hallway | Living | Entrance | Other`）または有効ドアへ接続する辺が 1 辺以上あること**、**②到達階 `void` 外周辺でも同様に幅 `>= 750mm` の開放接続辺が 1 辺以上あること** を必須検査（`Severity::Error`）する。
  - **Stage 3 コンパイラ（`hap-ai`）**: Blueprint の `entry_side_1f` / `exit_side_2f` で指定された具体的な辺が開放され通行可能部屋に接していることをコンパイル時に厳密検証する（[03 §4.4](./03-three-stage-pipeline-and-blueprint-compiler.md)）。

### 3.3 新設 `WALL-*` ルール（部屋・壁の幾何整合、`CoreGeometryOnly` 以外で有効）
| ルール ID | 対象 | 判定内容 | Severity |
| :--- | :--- | :--- | :---: |
| `WALL-001` | 室内外壁閉合（バルコニー除外・T字正規化） | 室内部屋（`RoomKind::Balcony` を除く）が 1 室以上ある階において、室内領域の外周を囲む `WallRole::Exterior` 群について **①同一直線上の接続セグメントを共線マージし、②T 字交差する端点でセグメントを正規化分割** したうえで、すべての頂点次数が偶数（閉ループ）であること、および室内外周辺に壁抜けがないことを検査する。<br>※ `RoomKind::Balcony` は屋外／半屋外扱いのため、バルコニーと室内が接する辺のみ室内側 `Exterior` 壁として閉ループに含め、バルコニー外側の手すり辺は `WALL-001` 閉ループ必須対象から除外する。 | `Error` |
| `WALL-002` | 重複壁 | 同一階内で 2 本の壁が同一直線上で正の長さ（`>= 100mm`）重なっている | `Error` |
| `WALL-003` | 部屋貫通壁 | ある壁の内部線分（端点除く）が、いずれかの非吹抜部屋ポリゴンの厳密内部（境界線上は除く）を貫通している | `Error` |

---

## 4. 新設 `PLAN-*` ルール（間取りプランニング品質の決定論的検証）

すべて `crates/hap-validator/src/plan_quality.rs`（新設モジュール）に実装し、`validate_document`（`CoreGeometryOnly` 以外のプロファイル）および `analyze_plan_metrics` から呼び出す。

### 4.1 共通ラスタライズ基盤（`FloorGridAnalysis`：原点 `(0,0)` 固定 ＋ `0.5P` サブグリッド）
- **座標原点**: **建物ローカル原点 `(0, 0)` 固定**（バウンディングボックス最小座標基準を禁止し、1 部屋の手動微調整で全セルがシフトする現象を防ぐ）。
- **基準サブセル解像度**: `pitch_mm = doc.building.module_grid.pitch_mm().0`。`sub_cell_mm = if pitch_mm % 2 == 0 { pitch_mm / 2 } else { pitch_mm }`（`Shaku910` なら `455mm`、`Meter1000` なら `500mm`）。これにより `subdivision = 1`（1P＝2×2 サブセル）と将来の `subdivision = 2`（0.5P＝1×1 サブセル、トイレ `1×1.5P`＝2×3 サブセル）の両方を量子化誤差ゼロで一貫判定する。
- **内部占有セルの定義（1F 階段との整合）**: 各サブセル中心点 `(sx * sub_cell_mm + sub_cell_mm / 2, sy * sub_cell_mm + sub_cell_mm / 2)` が、**①いずれかの `Room`（`Balcony` を除く室内部屋および 2F `Void`）、または ②当該階にある `Stair.footprint`（1F 階段独立セル占有）** に含まれる場合を「内部占有セル」とする（`Balcony` は別分類 `BalconyCell` として保持し、内部空白・室内面積から分離する）。
- **屋外 vs 内部空白の厳密分離（Flood Fill）**:
  - 占有サブセル全体のバウンディングボックスの外側へ 1 サブセル分の余白枠を設け、その枠から 4 近傍 BFS で到達可能な未割当サブセルをすべて **「屋外（`Exterior`）」** と分類する（L 字型・部分二階・凹み玄関ポーチ・バルコニー欠き込みを正しく屋外扱いできる）。
  - **外周から到達不能（部屋・階段群に囲まれて閉じ込められた未割当サブセル）**、または **室内外壁閉ループの厳密内部にある未割当サブセル** を **「内部未割当空白（`InternalVoid`）」** と分類する。

### 4.2 `PLAN-001` 〜 `PLAN-005` 仕様一覧

| ルール ID | 名称 | 決定論的判定ロジック | `BlueprintFull` 時 Severity | 診断に含まれる修正情報 |
| :--- | :--- | :--- | :---: | :--- |
| **`PLAN-001`** | 内部未割当スペース（謎の空きスペース） | `FloorGridAnalysis` で `InternalVoid` サブセルが **合計面積 `>= sub_cell_mm²`（1 サブセル以上）** 存在する場合に検出。 | **`Error`** | 空白セル座標リスト（1P 換算座標 `[(col, row), ...]`）、合計空白面積（m²）、各空白に隣接する部屋名候補リスト、外周近接時は「屋外 `.` へ凹ませる」ヒント |
| **`PLAN-002`** | 廊下・ホール面積過大 | 非吹抜室内部屋のうち `RoomKind::Hallway` 合計面積が、①同階の全非吹抜室内面積の **`effective_max_hallway`% 超**（既定 20%）、または ②2F 以上で居室（`Bedroom`/`Living`）が存在するのに **廊下合計面積 > 同階の最大居室面積** の場合に検出。 | **`Error`** | 実測廊下マス数・面積（畳）・比率（%）、上限値、削減目標マス数、隣接する拡張候補部屋名 |
| **`PLAN-003`** | 動線到達性・孤立部屋・寝室貫通 | ドア接続グラフ（共有辺かつ壁なし、または有効ドア開口あり。**窓・FIX窓は通路とみなさない**）を構築し BFS を実行。<br>・1F 起点：`Entrance`（なければ `Living`）<br>・2F 以上起点：階段到達吹抜に接する `Hallway`（なければ `Living`）<br>・2F 以上では `Bedroom` / `Storage` / `Bathroom` / `Toilet` の通り抜け不可。<br>・`Balcony` 以外の全非吹抜部屋が到達可能であること、かつ全居室に出入口が 1 つ以上あること。 | **`Error`** | 起点部屋名、到達不能な部屋名リスト、隣接共有壁のある接続候補（例：`HL <-> B2`） |
| **`PLAN-004`** | 部屋の飛び地（非連結） | 同一部屋（または Blueprint 内の同一 `room_key`）の占有サブセルが 4 近傍で 2 つ以上の連結成分に分かれている場合に検出。 | **`Error`** | 分裂した部屋名と各連結成分の代表セル座標 |
| **`PLAN-005A`** | 定型設備の最小フットプリント（ハード制約 3 種） | 占有サブセル集合に対する **最大内接軸平行矩形（Largest Axis-Aligned Rectangle：`O(W×H)` ヒストグラム法）の `(short_side_mm, long_side_mm)`** が以下を下回る場合に検出（`P = pitch_mm`）：<br>・`RoomKind::Bathroom`：**最小 `2P × 2P`**（1820×1820mm 等）<br>・`RoomKind::Toilet`：**`subdivision=1` 基準 `1P × 2P`（0.5P サブグリッド下限 `1P × 1.5P`）**<br>・`Stair`：**最小 `1P × 4P`（直階段）または `2P × 2P`（折り返し/L字）**<br>※ `Washroom` が `2P × 2P` 未満の場合は独立手洗い・2F セカンド洗面等を許容するため **`Warning`** 止まり。 | **`Error`**（3 種限定）<br>`Washroom` は `Warning` | 対象種別・部屋名、期待最小モジュール形状、実測最大内接矩形 `(short, long)` |
| **`PLAN-005B`** | 居室最小短辺 | `Living` / `Bedroom` / `Kitchen` の **最大内接軸平行矩形の短辺 `short_side_mm`** が **`2P` 未満**（例：1820mm 未満）。（L 字型 LDK に幅 1P の引き込みが付いても本体が `>= 2P` なら誤爆しない） | **`Error`** | 部屋名、実測最大内接短辺（mm）、期待 `>= 2P` |
| **`PLAN-005C`** | 居住性・Reward Hacking（ソフト制約） | 以下を検知して `Warning` 発行＋Evals スコア減点（`Escalated` 爆増防止のため初期は `Warning`）：<br>① **Reward Hacking（個室突起）**：`Bedroom` の総占有面積に対し、最大内接軸平行矩形の占有率が `80%` 未満（3 矩形以上の複雑な凹形状、または本体からはみ出す幅 1P の細い飛び出し）。<br>② **Reward Hacking（0.5畳収納乱立）**：同一階に面積 `<= 1P²`（0.5畳）の `Storage` が 3 室以上存在。<br>③ **騒音隣接**：`Bedroom` と `Bathroom` または `Toilet` が 600mm 以上直接壁を共有。<br>④ **収納不足**：建物全体の収納面積比率が `effective_min_storage`%（既定 10%）未満または収納 0 室。<br>⑤ **無窓居室**：`Living` / `Bedroom` に外壁窓（`Window` / `FixedWindow`）が 1 つもない。 | **`Warning`**（＋ Evals 減点） | 具体的部屋名・実測値・改善ヒント（例：「収納(WIC)を緩衝配置」「外周を屋外 `.` へ凹ませて余りマス解消」） |

---

## 5. `PlanQualityScore`（決定論的品質スコアラー）

`crates/hap-validator/src/plan_quality.rs` に、検証済みドキュメントに対する純粋関数 `score_floorplan_quality(doc, report) -> PlanQualityScore` を設ける（段階導入仕様：Phase 1.5a-1 では `hap-model` 変更を避けるため `total: u8` と `deductions`〔`axis` なし〕のみで実装し、Phase 1.5b で `DesignPrincipleAxis` 導入に合わせて `axis` / `axis_scores` を非破壊追加する。型定義は [04 §3.4](./04-activity-ui-design-brief-and-reviewer-ai.md) 参照）。

- **1.5a-1 での用途**: 2 層 Evals の客観比較指標（100 点満点からの減点方式）。
- **1.5b での用途**: レビュー AI の修正前後で「品質が退行していないか」を判定するベストスナップショット比較基準、および左サイドバー「設計方針」パネルへの軸別適合スコア表示（`doc.design_brief` 連動）。
- **主な減点・採点項目**:
  - `PLAN-005C`（Reward Hacking 突起・0.5畳収納乱立・騒音隣接・無窓居室・収納率不足）の件数・度合い
  - 廊下率（例：15% 以下＝減点 0、15〜20%＝軽微減点）
  - 上下階外壁の直下率（100%＝減点 0、50〜99%＝不足率に応じた減点）
  - （1.5b 拡張）`DesignBrief.priority_ranking` に応じた 7 軸の重み付け係数

---

## 6. 旧 `check_ai_layout_quality` 廃止と `OPEN-004-SKIPPED` の扱い

1. `crates/hap-ai/src/lib.rs` の `check_ai_layout_quality` および `polish_turn`（Fail-Open 2 ターンループ）を **削除** する。
2. PR #10 で導入された `OPEN-004-SKIPPED`（ドアスキップ救済）について：
   - Blueprint コンパイラ経路では Rust 側が隅寄せ→逆端→中央→引き戸変換まで決定論的に配置するため、`OPEN-004` によるドアスキップ自体が構造上ほぼ発生しない。
   - 従来の `propose_layout_patch` 経路で `OPEN-004-SKIPPED` が発生した場合でも、スキップ後の `partial_batch` を `dry_run_with_profile(..., ValidationProfile::IncrementalPatch)` へ必ず通し、**ドアをスキップした結果として新たな孤立部屋（`PLAN-003` 退行）が発生した場合は `WaitingForApproval` へ通さず差し戻す**。

---

## 7. Phase 1.5a-1（Validator / Engine）必須テストケース一覧

| ID | 対象 | 種別 | 検証内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-19V-01` | `hap-validator` | `PLAN-001` | L 字型建物の中央に閉じ込められた 1 マス空白は `Error`＋セル座標返却、L 字の凹み（外周接続）は屋外判定で通過 |
| `T-19V-02` | `hap-validator` | `PLAN-002` | 2F 廊下 24%（上限 20% 超過）および「2F 廊下 8 畳 > 最大居室 6 畳」が `Error`、廊下 14% は通過 |
| `T-19V-03` | `hap-validator` | `PLAN-003` | ドアのない孤立部屋・窓のみで繋がる部屋・2F 寝室を通り抜けないと行けない部屋が `Error` |
| `T-19V-04` | `hap-validator` | `PLAN-004` | 同一部屋の非連結（飛び地）セル構成が `Error` |
| `T-19V-05` | `hap-validator` | `PLAN-005A` | `1×3P` 浴室・`1×1P` トイレ・`1×2P` 階段が `Error`；`2×2P` 浴室・`1×2P` トイレ・`2×2P` 階段は通過；`1×1P` 独立手洗い（`Washroom`）は `Warning` 通過 |
| `T-19V-06` | `hap-validator` | `PLAN-005B` | 短辺 `1P`（910mm）の `Bedroom` が `Error`、L 字型 LDK（本体 `4×4P`＋`1×2P` キッチン引き込み）は最大内接矩形短辺 `>= 2P` で通過 |
| `T-19V-07` | `hap-validator` | `PLAN-005C` | `Bedroom` の 1 マス突起（最大内接占有率 `< 80%`）および `0.5畳` 収納 3 室乱立が `Warning` 発行＋`PlanQualityScore` 減点（`Error` にしない） |
| `T-19V-08` | `hap-validator` | `STRUCT-001` | 部分二階で 1F 投影内だが下階壁直上にない `is_load_bearing: false` 2F 外壁（外壁直下率 `>= 50%`）は `Warning` 許容、外壁直下率 `< 50%` は `Error` |
| `T-19V-09` | `hap-validator` | `STRUCT-001` | 2F 居室の 1F 外はみ出しは `Error`、`RoomKind::Balcony` の 1P 以内片持ちは `Warning` 許容、2P 片持ちは `Error` |
| `T-19V-10` | `hap-validator` | `STRUCT-003` | 1F 階段上がり口または 2F 階段上がり切り口が壁で全周塞がれている場合に `Error` |
| `T-19V-11` | `hap-validator` | `WALL-001..003` | 外壁未閉合（T字分割正規化後の閉ループ確認・バルコニー外周は除外）・重複壁（重なり `>= 100mm`）・部屋内部貫通壁がそれぞれ `Error` |
| `T-19V-12` | `hap-engine` | `IncrementalPatch` | 既存の空きスペース（`PLAN-001` 残存）がある手動編集途中図面に対し、`dry_run_with_profile(..., IncrementalPatch)` で LDK への窓追加パッチは `Warning` 扱いで **通過** すること |
| `T-19V-13` | `hap-engine` | `IncrementalPatch` | 既存図面からドアを削除して新たに孤立部屋（`PLAN-003` 退行）を作る AI パッチは `Error` で **拒否** されること |
| `T-19V-14` | `hap-engine` | `BlueprintFull` | `dry_run_with_profile(..., BlueprintFull)` 時は `PLAN-001`〜`PLAN-005B` が 1 件でもあれば必ず `ValidationFailed`（Fail-Closed） |
| `T-19V-15` | `hap-ai` / 全クレート | 既存回帰 | `ValidationConfig::default()` が `CoreGeometryOnly` であるため、既存の `phase0`〜`phase18` 全テスト（`sample_two_story_house()` の `diagnostics.is_empty()` 含む）が無破壊通過すること |
