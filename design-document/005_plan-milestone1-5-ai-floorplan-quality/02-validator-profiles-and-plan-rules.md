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
/// 検証の強制プロファイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ValidationProfile {
    /// Blueprint 一括生成・階丸ごと再設計向け（幾何・構造・法規・WALL-*・PLAN-* ハード項目すべて Error＝Fail-Closed）。
    BlueprintFull,
    /// 既存図面への AI 部分修正向け（幾何・構造・法規・WALL-* は Error、PLAN-* は「非退行」のみ Error、既存残存違反は Warning）。
    #[default]
    IncrementalPatch,
    /// 人間の手動ドラフト編集向け（全診断を返すが適用ブロックはしない。UI 下部診断パネルへ一覧表示）。
    HumanDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationConfig {
    pub upper_wall_alignment_tolerance: Mm,
    pub min_room_area_mm2: i128,
    #[serde(default)]
    pub profile: ValidationProfile,
    /// 階ごとの廊下・ホール面積比率上限（既定: 20 = 20%、1.5b の DesignBrief 連動で 15〜22% 等へ調整可）。
    #[serde(default = "default_max_hallway_ratio_percent")]
    pub max_hallway_ratio_percent: u8,
    /// 推奨収納率下限（既定: 10 = 10%、Warning 基準）。
    #[serde(default = "default_min_storage_ratio_percent")]
    pub min_storage_ratio_percent: u8,
}
```

### 2.2 既存テスト・部分修正との互換性（重要）
- `ValidationConfig::default()` の既定プロファイルは **`IncrementalPatch`** とする。
  - これにより、既存の `hap-validator` / `hap-engine` / `hap-ai` 単体テスト（部屋 1 つだけ作成するフィクスチャや部分パッチテスト）が `PLAN-001` や `PLAN-003` で誤爆して大量破壊されるのを防ぐ。
- `compile_floorplan_blueprint` からの `dry_run` / `apply` 時のみ、明示的に **`ValidationProfile::BlueprintFull`**（`PatchBatch` または `dry_run_with_profile`）を指定して Fail-Closed を強制する。

### 2.3 `IncrementalPatch` における「PLAN-* 非退行（Non-Regression）」アルゴリズム（`hap-engine`）
`ChangeSource::AiProposal` かつ `ValidationProfile::IncrementalPatch` の場合、`hap-engine` は以下を実行する：

1. **変更前ベースライン評価**: `before_report = validate_document(&self.document, &blueprint_full_cfg)` を算出。
2. **変更後ステージング評価**: `after_report = validate_document(&staged, &blueprint_full_cfg)` を算出。
3. **非 PLAN ルール（`SITE-*`, `ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`, `WALL-*`）**:
   - `after_report` に `Severity::Error` が 1 件でもあれば即座に `EngineError::ValidationFailed` で拒否（従来どおり厳格）。
4. **`PLAN-*` ルールの非退行判定**:
   - 階ごと・ルール ID ごとに `before_count` と `after_count`（および `PLAN-001` は総空白面積 `gap_area_mm2`、`PLAN-002` は最大廊下率 `hallway_pct_x100`）を比較する。
   - **悪化と判定する条件（`Severity::Error` へ昇格して拒否）**:
     - `after_count > before_count`（新しい `PLAN-*` 違反を増やした）
     - `PLAN-001` の未割当空白面積が変更前より増加した
     - `PLAN-002` の階別廊下率が上限超過かつ変更前より悪化した
     - `PLAN-003` で変更前には到達可能だった部屋が新たに孤立した（`OPEN-004` スキップ後も含む）
   - **変更前から残存していた悪化していない `PLAN-*` 違反**: `Severity::Warning` へ降格して `ValidationReport` へ残し、部分修正の適用自体は通す（UI 診断パネルにも引き続き表示される）。

---

## 3. 既存ルール強化（`STRUCT-001`, `STRUCT-003`）と新設 `WALL-*`

### 3.1 `STRUCT-001` 強化（外壁直下ズレ＆2F オーバーハング分離）
- **対象ファイル**: `crates/hap-validator/src/document.rs`
- **判定ルール**:
  1. **外壁の直下整合（バイパス禁止）**:
     - 上階（`floor_index >= 2`）の `wall.role == WallRole::Exterior` の壁は、**`is_load_bearing` の値に関わらず** 下階壁直上（許容差 `0mm`）になければ `Severity::Error` とする（ただし下述の片持ちバルコニー外周壁のみ除外して `Warning` 許容）。
     - 上階 `WallRole::InteriorPartition` は従来どおり `is_load_bearing == true` なら `Error`、`false` なら `Warning`。
  2. **2F 床面オーバーハング検査（新規サブチェック `STRUCT-001`）**:
     - 上階の各部屋 `room` について、下階の全非吹抜・吹抜部屋ポリゴン和集合に対する包含をグリッド／多角形被覆（`polygon_covered_by_union`）で検査する。
     - **`room.kind != RoomKind::Balcony`（居室・廊下・水回り・収納等）**: 下階投影領域から 1mm でもはみ出していれば **`Severity::Error`**（宙に浮いた 2F を完全禁止）。
     - **`room.kind == RoomKind::Balcony`**: はみ出し量（下階外周からの最大突出距離）が **1 モジュール（`pitch_mm()`、例：910mm）以内** であれば **`Severity::Warning`**（日本の一般的な片持ちバルコニーを許容）、1 モジュール超は **`Severity::Error`**。

### 3.2 `STRUCT-003` 強化（階段 1F 上がり口・2F 上がり切り口クリアランス）
- 現行の「2F 吹抜 `void` 完全被覆＆居室床非衝突」に加え、以下を必須検証する：
  - 階段に紐づく乗降辺（Blueprint 経由なら `entry_side_1f` / `exit_side_2f`、汎用モデル検査時は `stair.footprint` の外周辺のうち隣接する非壁アクセス可能辺）について：
    - **1F 上がり口**：少なくとも 1 辺（幅 `>= 750mm`）がソリッド壁で塞がれず、廊下・ホール・LDK・玄関等の通行可能部屋（または有効ドア開口）へ連続接続していること。塞がれていれば `STRUCT-003`（`Severity::Error`）。
    - **2F 上がり切り口**：2F `void` 領域の少なくとも 1 辺（幅 `>= 750mm`）がソリッド壁で塞がれず、2F ホール／廊下／LDK 等の通行可能部屋（または有効ドア開口）へ接続していること。塞がれていれば `STRUCT-003`（`Severity::Error`）。

### 3.3 新設 `WALL-*` ルール（部屋・壁の幾何整合）
| ルール ID | 対象 | 判定内容 | Severity |
| :--- | :--- | :--- | :---: |
| `WALL-001` | 外壁閉合 | 部屋が存在する階で `WallRole::Exterior` の壁群が閉ループ（各端点の次数が偶数・原則 2）を形成していない、または部屋の外周境界辺のうち外壁・隣接部屋で覆われていない開放辺がある | `Error`（部屋 1 つ以上の階。空階は対象外） |
| `WALL-002` | 重複壁 | 同一階内で 2 本の壁が同一直線上で正の長さ（`>= 100mm`）重なっている | `Error` |
| `WALL-003` | 部屋貫通壁 | ある壁の内部線分（端点除く）が、いずれかの非吹抜部屋ポリゴンの厳密内部（境界線上は除く）を貫通している | `Error` |

---

## 4. 新設 `PLAN-*` ルール（間取りプランニング品質の決定論的検証）

すべて `crates/hap-validator/src/plan_quality.rs`（新設モジュール）に実装し、`validate_document` から呼び出す。

### 4.1 共通ラスタライズ基盤（`FloorGridAnalysis`）
- 基準ピッチ：`cell_mm = doc.building.module_grid.pitch_mm().0`（`Shaku910` なら `910mm`、`Meter1000` なら `1000mm`、`Custom(p)` なら `p`）。
- 各階の全部屋・階段のバウンディングボックスを `cell_mm` 格子へ量子化し、各セル中心点 `(cx, cy)` がどの部屋／吹抜／階段ポリゴンに含まれるかを整数点包含判定で決定論的にラスタライズする。
- **屋外 vs 内部空白の厳密分離（Flood Fill）**:
  - バウンディングボックスの外側に 1 セル分の余白枠を設け、その枠から 4 近傍 BFS で到達可能な未割当セルをすべて **「屋外（`Exterior`）」** と分類する（これにより L 字型・部分二階・凹み玄関ポーチ・バルコニー欠き込みを正しく屋外扱いできる）。
  - **外周から到達不能（部屋群に囲まれて閉じ込められた未割当セル）**、または **外壁閉ループの厳密内部にある未割当セル** を **「内部未割当空白（`InternalVoid`）」** と分類する。

### 4.2 `PLAN-001` 〜 `PLAN-005` 仕様一覧

| ルール ID | 名称 | 決定論的判定ロジック | `BlueprintFull` 時 Severity | 診断に含まれる修正情報 |
| :--- | :--- | :--- | :---: | :--- |
| **`PLAN-001`** | 内部未割当スペース（謎の空きスペース） | `FloorGridAnalysis` で `InternalVoid` セルが **1 マス以上** 存在する場合に検出。 | **`Error`** | 空白セル座標リスト `[(col, row), ...]`、合計空白面積（m²）、各空白に隣接する部屋名候補リスト、外周近接時は「屋外 `.` へ凹ませる」ヒント |
| **`PLAN-002`** | 廊下・ホール面積過大 | 非吹抜部屋のうち `RoomKind::Hallway` 合計面積が、①同階の全非吹抜面積の **`max_hallway_ratio_percent`% 超**（既定 20%）、または ②2F 以上で居室（`Bedroom`/`Living`）が存在するのに **廊下合計面積 > 同階の最大居室面積** の場合に検出。 | **`Error`** | 実測廊下マス数・面積（畳）・比率（%）、上限値、削減目標マス数、隣接する拡張候補部屋名 |
| **`PLAN-003`** | 動線到達性・孤立部屋・寝室貫通 | ドア接続グラフ（共有辺かつ壁なし、または有効ドア開口あり。**窓・FIX窓は通路とみなさない**）を構築し BFS を実行。<br>・1F 起点：`Entrance`（なければ `Living`）<br>・2F 以上起点：階段到達吹抜に接する `Hallway`（なければ `Living`）<br>・2F 以上では `Bedroom` / `Storage` / `Bathroom` / `Toilet` の通り抜け不可。<br>・`Balcony` 以外の全非吹抜部屋が到達可能であること、かつ全居室に出入口が 1 つ以上あること。 | **`Error`** | 起点部屋名、到達不能な部屋名リスト、隣接共有壁のある接続候補（例：`HL <-> B2`） |
| **`PLAN-004`** | 部屋の飛び地（非連結） | 同一部屋（または Blueprint 内の同一 `room_key`）の占有セルが 4 近傍で 2 つ以上の連結成分に分かれている場合に検出。 | **`Error`** | 分裂した部屋名と各連結成分の代表セル座標 |
| **`PLAN-005A`** | 定型設備の最小フットプリント（ハード制約 3 種） | 部屋バウンディングボックス／内接最大矩形が以下を下回る場合に検出（`P = module_grid.pitch_mm()`）：<br>・`RoomKind::Bathroom`：**最小 `2×2P`**（1820×1820mm 等）<br>・`RoomKind::Toilet`：**最小 `1×2P`**（将来 `subdivision=2` 時は `1×1.5P`）<br>・`Stair`：**最小 `1×4P`（直階段）または `2×2P`（折り返し/L字）**<br>※ `Washroom` が `2×2P` 未満の場合は独立手洗い・2F セカンド洗面等を許容するため **`Warning`** 止まり。 | **`Error`**（3 種限定）<br>`Washroom` は `Warning` | 対象種別・部屋名、期待最小モジュール形状、実測寸法（mm / P） |
| **`PLAN-005B`** | 居室最小短辺 | `Living` / `Bedroom` / `Kitchen` の最小幅（内接幅）が **`2P` 未満**（例：1820mm 未満）。 | **`Error`** | 部屋名、実測短辺（mm）、期待 `>= 2P` |
| **`PLAN-005C`** | 居住性・Reward Hacking（ソフト制約） | 以下を検知して `Warning` 発行＋Evals スコア減点（`Escalated` 爆増防止のため初期は `Warning`）：<br>① **Reward Hacking（個室突起）**：`Bedroom` が 3 矩形以上の複雑な凹多角形、または幅 `1P` の細い飛び出しを持つ。<br>② **Reward Hacking（0.5畳収納乱立）**：同一階に面積 `<= 1P²`（0.5畳）の `Storage` が 3 室以上存在。<br>③ **騒音隣接**：`Bedroom` と `Bathroom` または `Toilet` が 600mm 以上直接壁を共有。<br>④ **収納不足**：建物全体の収納面積比率が `min_storage_ratio_percent`%（既定 10%）未満または収納 0 室。<br>⑤ **無窓居室**：`Living` / `Bedroom` に外壁窓（`Window` / `FixedWindow`）が 1 つもない。 | **`Warning`**（＋ Evals 減点） | 具体的部屋名・実測値・改善ヒント（例：「収納(WIC)を緩衝配置」「外周を屋外 `.` へ凹ませて余りマス解消」） |

---

## 5. `PlanQualityScore`（決定論的品質スコアラー）

`crates/hap-validator/src/plan_quality.rs` に、検証済みドキュメントに対する純粋関数 `score_floorplan_quality(doc, report, design_brief) -> PlanQualityScore` を設ける。

- **1.5a-1 での用途**: 2 層 Evals の客観比較指標（100 点満点からの減点方式）。
- **1.5b での用途**: レビュー AI の修正前後で「品質が退行していないか」を判定するベストスナップショット比較基準、および左サイドバー「設計方針」パネルへの軸別適合スコア表示。
- **主な減点・採点項目**:
  - `PLAN-005C`（Reward Hacking 突起・0.5畳収納乱立・騒音隣接・無窓居室・収納率不足）の件数・度合い
  - 廊下率（例：15% 以下＝減点 0、15〜20%＝軽微減点）
  - 上下階外壁・耐力壁の直下率
  - （1.5b 拡張）`DesignBrief.priority_ranking` に応じた 7 軸の重み付け係数

---

## 6. 旧 `check_ai_layout_quality` 廃止と `OPEN-004-SKIPPED` の扱い

1. `crates/hap-ai/src/lib.rs` の `check_ai_layout_quality` および `polish_turn`（Fail-Open 2 ターンループ）を **削除** する。
2. PR #10 で導入された `OPEN-004-SKIPPED`（ドアスキップ救済）について：
   - Blueprint コンパイラ経路では Rust 側が隅寄せ→逆端→中央→引き戸変換まで決定論的に配置するため、`OPEN-004` によるドアスキップ自体が構造上ほぼ発生しない。
   - 従来の `propose_layout_patch` 経路で `OPEN-004-SKIPPED` が発生した場合でも、スキップ後の `partial_batch` を `validate_document`（`IncrementalPatch` 非退行チェック）へ必ず通し、**ドアをスキップした結果として新たな孤立部屋（`PLAN-003` 退行）が発生した場合は `WaitingForApproval` へ通さず差し戻す**。

---

## 7. Phase 1.5a-1（Validator / Engine）必須テストケース一覧

| ID | 対象 | 種別 | 検証内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-19V-01` | `hap-validator` | `PLAN-001` | L 字型建物の中央に閉じ込められた 1 マス空白は `Error`＋セル座標返却、L 字の凹み（外周接続）は屋外判定で通過 |
| `T-19V-02` | `hap-validator` | `PLAN-002` | 2F 廊下 24%（上限 20% 超過）および「2F 廊下 8 畳 > 最大居室 6 畳」が `Error`、廊下 14% は通過 |
| `T-19V-03` | `hap-validator` | `PLAN-003` | ドアのない孤立部屋・窓のみで繋がる部屋・2F 寝室を通り抜けないと行けない部屋が `Error` |
| `T-19V-04` | `hap-validator` | `PLAN-004` | 同一部屋の非連結（飛び地）セル構成が `Error` |
| `T-19V-05` | `hap-validator` | `PLAN-005A` | `1×3P` 浴室・`1×1P` トイレ・`1×2P` 階段が `Error`；`2×2P` 浴室・`1×2P` トイレ・`2×2P` 階段は通過；`1×1P` 独立手洗い（`Washroom`）は `Warning` 通過 |
| `T-19V-06` | `hap-validator` | `PLAN-005B` | 短辺 `1P`（910mm）の `Bedroom` が `Error`、`2P` 以上は通過 |
| `T-19V-07` | `hap-validator` | `PLAN-005C` | `Bedroom` の 1 マス突起および `0.5畳` 収納 3 室乱立が `Warning` 発行＋`PlanQualityScore` 減点（`Error` にしない） |
| `T-19V-08` | `hap-validator` | `STRUCT-001` | `is_load_bearing: false` の 2F 外壁が 1F 外壁からズレていれば `Error`（バイパス不能） |
| `T-19V-09` | `hap-validator` | `STRUCT-001` | 2F 居室の 1F 外はみ出しは `Error`、`RoomKind::Balcony` の 1P 以内片持ちは `Warning` 許容、2P 片持ちは `Error` |
| `T-19V-10` | `hap-validator` | `STRUCT-003` | 1F 階段上がり口または 2F 階段上がり切り口が壁で全周塞がれている場合に `Error` |
| `T-19V-11` | `hap-validator` | `WALL-001..003` | 外壁未閉合・重複壁（重なり `>= 100mm`）・部屋内部貫通壁がそれぞれ `Error` |
| `T-19V-12` | `hap-engine` | `IncrementalPatch` | 既存の空きスペース（`PLAN-001` 残存）がある手動編集途中図面に対し、LDK への窓追加パッチは `Warning` 扱いで **通過** すること |
| `T-19V-13` | `hap-engine` | `IncrementalPatch` | 既存図面からドアを削除して新たに孤立部屋（`PLAN-003` 退行）を作る AI パッチは `Error` で **拒否** されること |
| `T-19V-14` | `hap-engine` | `BlueprintFull` | `BlueprintFull` プロファイル時は `PLAN-001`〜`PLAN-005B` が 1 件でもあれば必ず `ValidationFailed`（Fail-Closed） |
| `T-19V-15` | `hap-ai` | 既存回帰 | 既存の `phase0`〜`phase18` 全テストが `ValidationConfig::default()`（`IncrementalPatch`）で無破壊通過すること |
