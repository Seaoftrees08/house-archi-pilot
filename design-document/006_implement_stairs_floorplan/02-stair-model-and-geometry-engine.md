# 02. 階段モデル・5種コーナー幾何エンジン・住宅設備モデル(M2対応)・面積集計整合設計

本書は、**Slice B-1**（階段モデル・5種コーナー幾何・階段/バルコニー面積算入：`hap-model`, `hap-geometry`, `hap-storage`, `hap-estimator`）および **Slice B-3**（主要住宅設備永続モデル・家具スケール視覚ガイド：`hap-model`, `hap-geometry`）の詳細仕様を定める。

---

## 1. `hap-model` 階段モデル拡張（Slice B-1）

### 1.1 方位・回り方向・5種コーナー構成型（`crates/hap-model/src/document.rs`）

現在 `hap-ai::budget::CardinalSide` にある 4 方位型を **`hap-model` へ正本昇格** し、`hap-ai` からは `hap_model::CardinalSide` を再エクスポートする。

```rust
/// 建物ローカル座標系の 4 方位（+X: East, +Y: North, -X: West, -Y: South）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CardinalSide {
    North,
    South,
    East,
    West,
}

/// L字・U字階段の昇降時回り方向（平面図を上から見た進行方向の曲がり方）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairTurnDirection {
    /// 上りながら右折（時計回り）。
    #[default]
    Clockwise,
    /// 上りながら左折（反時計回り）。
    CounterClockwise,
}

/// 階段のコーナー・踊り場構成（日本の木造住宅 910mm/1000mm モジュール実務標準 5 プリセット）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairCornerStyle {
    /// フラット踊り場（L字: 1×1P 平場、U字: 2×1P 1枚踊り場、Straight: 踊り場なし）。最も安全。
    #[default]
    FlatLanding,
    /// 2 分割踊り場（U字 180°折り返しを中央 1 段差の 2 枚平場で構成。三角段なしで 1 段確保）。
    SplitLanding2,
    /// 90°あたり 2 段回り（45°分割：L字＝2段回り、U字＝4段回り）。1坪（2P×2P）U字の標準バランス型。
    Winder2Per90,
    /// 90°あたり 3 段回り（30°分割：L字＝3段回り、U字＝6段回り）。狭小・3階建・高階高向け。
    Winder3Per90,
    /// 直階段の中踊り場（Straight の途中に 1P 分のフラット踊り場を設置し転落リスクを軽減）。
    MidLanding,
}
```

#### 実務 9 プリセット対応表（UI プリセット＆AI 選択指針）

| プリセット名 | `StairKind` | `StairCornerStyle` | 標準フットプリント（910mm 尺） | 特徴・推奨シーン |
| :--- | :--- | :--- | :--- | :--- |
| **直階段（標準）** | `Straight` | `FlatLanding` | `1P × 4P` (910×3640) | 省面積・リビング階段向き |
| **直階段（中踊り場付）** | `Straight` | `MidLanding` | `1P × 5P` (910×4550) | 長尺だが転落時の安全性を確保 |
| **L字・踊り場** | `LShaped` | `FlatLanding` | `2P × 3P`〜`3P × 3P` | 90°折れ＋平場、安全性高 |
| **L字・2段回り** | `LShaped` | `Winder2Per90` | `2P × 3P` | 45°分割の 2 段回り、踏面広め |
| **L字・3段回り** | `LShaped` | `Winder3Per90` | `2P × 2P`〜`2P × 3P` | 省スペース（オフセット放射中心で 300mm 位置踏面を確保） |
| **U字・1枚踊り場** | `UShaped` | `FlatLanding` | `2P × 3P` (1820×2730) | 最高安全性・標準ゆとりプラン |
| **U字・2分割踊り場** | `UShaped` | `SplitLanding2` | `2P × 2.5P`〜`2P × 3P` | 三角段ゼロで 1 段稼げる実務人気型 |
| **U字・4段回り** | `UShaped` | `Winder2Per90` | `2P × 2P`〜`2P × 2.5P` | 1坪折り返しの標準バランス型（45°×2コーナー） |
| **U字・6段回り** | `UShaped` | `Winder3Per90` | `2P × 2P` (1820×1820) | 1坪に緩やか勾配（15〜16段）を収める定番 |

### 1.2 `Stair` 構造体拡張＆`step_count` 厳密定義（後方互換維持）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stair {
    pub id: StairId,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub width: Mm,
    /// 蹴上げ段数（riser count）。
    /// 日本の木造住宅実務標準（上階床を最上踏面とする上がり切り方式）に準拠し、
    /// 例: step_count = 14 のとき蹴上 14 段・踏面 13 面（riser_height * step_count ≈ floor_height）。
    pub step_count: u16,
    pub riser_height: Mm,
    pub tread_depth: Mm,
    pub from_floor: FloorId,
    pub to_floor: FloorId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_side: Option<CardinalSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_side: Option<CardinalSide>,
    #[serde(default)]
    pub turn_direction: StairTurnDirection,
    #[serde(default)]
    pub corner_style: StairCornerStyle,
}
```

### 1.3 `hap-storage` 既存マイグレーション拡張（`crates/hap-storage/src/lib.rs`）
M1.5a-2 で実装済みの `migrate_project_json`（現在 `1 => SCHEMA_VERSION(2)`）について、`SCHEMA_VERSION` を `3` へ更新し、分岐を `1 | 2 =>` とする 1 行拡張で v1・v2 `.hap-savefile` をともに透過マイグレーションする。

---

## 2. 階段 2D 建築ジオメトリ算出エンジン（`crates/hap-geometry/src/stair.rs`・Slice B-1）

### 2.1 出力型定義（`StairGeometry2D`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment2 {
    pub start: Point2,
    pub end: Point2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairTreadLine {
    pub segment: Segment2,
    pub is_above_cut: bool,
    /// 1-indexed の蹴上番号（1..=step_count）。
    pub step_index: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairGeometry2D {
    pub resolved_entry_side: CardinalSide,
    pub resolved_exit_side: CardinalSide,
    pub tread_lines: Vec<StairTreadLine>,
    pub landing_polygons: Vec<Vec<Point2>>,
    pub walk_path: Vec<Point2>,
    pub lower_walk_path: Vec<Point2>,
    pub cut_line: Option<Segment2>,
    pub up_label_pos: Point2,
    pub dn_label_pos: Point2,
    pub entry_opening_edge: Segment2,
    pub exit_opening_edge: Segment2,
    pub upper_guardrail_edges: Vec<Segment2>,
    pub center_divider: Option<Segment2>,
    /// 直線踏面区間の有効水平延長合計（mm：踊り場・回り段コーナー長を控除した実直線踏面長）。
    pub straight_run_mm: i64,
    /// 直線区間に割り当てられる踏面枚数（`step_count - 1 - コーナー/踊り場消費踏面数`）。
    pub straight_tread_count: u16,
    /// 回り段の「有効踏板の狭い方の端から 300mm 位置」における最小実測踏面（mm、回り段なし時は None）。
    pub min_winder_tread_at_300mm: Option<i64>,
}
```

### 2.2 蹴上数・踏面数・直線延長・回り段 300mm 計測の厳密定義

1. **蹴上数 `N = stair.step_count` と踏面数・直線水平延長 `straight_run_mm` の関係**（上がり切り方式：総踏面数 = `N - 1`、ただしコーナー/踊り場が消費する段差数を控除）：
   - **`Straight` + `FlatLanding`**: `corner_treads = 0`, `straight_tread_count = N - 1`, `straight_run_mm = L`（フットプリント進行長）。実測直線踏面 = `L / (N - 1)`。
   - **`Straight` + `MidLanding`**: 中踊り場 1 枚（奥行 `W`）が 1 踏面を占有するため、`straight_tread_count = N - 2`, `straight_run_mm = L - W`。
   - **`UShaped`（レーン幅 `W_flight = perp_span / 2`、折り返し奥行 `W_flight`、往路＋復路の直線長合計 `2 * (L - W_flight)`）**:
     - `FlatLanding`（1 枚踊り場）: 踊り場 1 踏面消費 → `straight_tread_count = N - 2`, `straight_run_mm = 2 * (L - W_flight)`。
     - `SplitLanding2`（2 分割踊り場）: 中央 1 段差込みで 2 踏面消費 → `straight_tread_count = N - 3`, `straight_run_mm = 2 * (L - W_flight)`。
     - `Winder2Per90`（4 段回り）: コーナー 4 踏面消費 → `straight_tread_count = N - 5`, `straight_run_mm = 2 * (L - W_flight)`。
     - `Winder3Per90`（6 段回り）: コーナー 6 踏面消費 → `straight_tread_count = N - 7`, `straight_run_mm = 2 * (L - W_flight)`。
   - **`LShaped`（コーナー `W_flight × W_flight`、往路直線 `L1 - W_flight` ＋ 復路直線 `L2 - W_flight`）**:
     - `FlatLanding`: 1 踏面消費、`Winder2Per90`: 2 踏面消費、`Winder3Per90`: 3 踏面消費。
2. **建築基準法施行令第23条第2項「回り段 300mm 位置踏面（`min_winder_tread_at_300mm`）」の決定論定義**:
   - **基準点**: コーナーの壁芯内隅ではなく、中仕切り壁厚/手すり芯（片側 `HALF_DIVIDER = 60mm`、すなわち有効幅内端）を控除した **有効踏板の狭い方の端** とする。
   - **測定距離**: 有効踏板の狭い方の端からコーナー外周方向へ `300mm` 離れた測定線上における、隣接する 2 本の蹴上段板線間の **最短垂直距離（踏面奥行）**（mm、整数丸め）。
   - **1 坪 6 段回り（`Winder3Per90`）のプレカット実務準拠ジオメトリ（自己矛盾防止）**:
     - 単純に内隅一点から 30° 均等放射すると `300 * sin(30°) = 150.0mm` ちょうどとなり丸め誤差で自前 `STAIR-003` に落ちる。
     - 日本のプレカット木造住宅の実務納まりに倣い、`Winder3Per90` の 2 本の斜め蹴上線は内隅中心をそのまま使わず、**放射基準点を内隅からコーナー背後方向（中仕切り内側＝踏板から離れる方向）へ `40mm` オフセット（＋有効段鼻/蹴込み代 `20mm` を踏面加算）** した位置で 30°/60° 分割線を生成する。
     - これにより標準 910mm モジュール（有効幅 790mm）の 1 坪 U 字 6 段回りは `min_winder_tread_at_300mm ≈ 162mm`（法定 `>= 150mm` を安定通過、かつ 170mm 未満のため安全注意 `Warning` 対象）となり、幅不足・狭小変形時のみ `Error`（`< 150mm`）として正確に検出できる。
3. **未指定時フォールバック**: `entry_side == None` の旧データは AABB 長辺と `kind` から決定論推論。
4. **`recommended_stair_dimensions(floor_height, kind, footprint, corner_style)`**: `step_count`（蹴上数）を蹴上 190〜215mm 目標で算出し、上記式から `straight_tread_count` と整合する `riser_height` / `tread_depth` を返す。

---

## 3. 主要住宅設備モデル & 家具スケール視覚ガイド（Slice B-3・Milestone 2 3D 対応）

### 3.1 `hap-model` 設備永続モデル（`crates/hap-model/src/document.rs` / `id.rs`）

2D ポリゴンおよび Milestone 2 の Godot 3D モデルを一意に復元できるよう、`origin` 基準点・L 型左右勝手・II 型通路幅をすべて厳密定義する。

```rust
pub struct FixtureId(Uuid);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum KitchenLayout {
    #[default]
    IStyle,
    LStyle,
    Peninsula,
    Island,
    ParallelTwoRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ToiletStyle {
    /// タンクあり（標準：奥行 760mm、背面タンク形状）
    #[default]
    Tanked,
    /// タンクレス（一体型：奥行 670mm）
    Tankless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VanityStyle {
    #[default]
    SingleBowl,
    WideCounter,
    DoubleBowl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureSpec {
    Kitchen {
        layout: KitchenLayout,
        /// L型時の副カウンター長（主カウンター端から正面側へ伸びる長さ、mm）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secondary_length_mm: Option<Mm>,
        /// L型時の左右勝手（`facing` 正面から見て Left 側へ折れるか Right 側へ折れるか）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        l_turn_side: Option<SwingSide>,
        /// II型（ParallelTwoRow）の列間通路幅、または has_cupboard 時の背面カップボード離隔（mm、未指定時既定 950mm）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aisle_width_mm: Option<Mm>,
        /// 背面カップボード有無（奥行 450mm 固定基準、背面側へ aisle_width_mm 離して配置）。
        #[serde(default)]
        has_cupboard: bool,
    },
    Toilet {
        style: ToiletStyle,
        #[serde(default)]
        has_handwash_counter: bool,
    },
    Vanity {
        style: VanityStyle,
    },
    WashingMachine {
        #[serde(default)]
        is_drum_type: bool,
    },
    Bathtub {
        unit_size_code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub id: FixtureId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<RoomId>,
    pub name: String,
    pub spec: FixtureSpec,
    /// 設備ローカル原点（mm）：`facing`（正面＝使用者側）方向を +V、その右手を +U としたときの
    /// **背面左端コーナー `(u=0, v=0)`** の建物ローカル座標。
    /// これにより `facing` 回転・壁付け配置・2D ポリゴン・3D メッシュ配置が一意に定まる。
    pub origin: Point2,
    pub facing: CardinalSide,
    /// ローカル +U 方向（間口幅 W）、+V 方向（奥行 D）、高さ H、床面からの設置高さ elevation。
    pub width: Mm,
    pub depth: Mm,
    pub height: Mm,
    #[serde(default)]
    pub elevation: Mm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
}
```

- `PatchOp` に `AddFixture`, `UpdateFixture`, `RemoveFixture` を追加し、`LockTarget::Fixture(FixtureId)` でロック保護にも対応する。

### 3.2 初期定番プリセットカタログ（`crates/hap-geometry/src/fixture.rs`）

データ型はキッチン 5 形状・任意寸法にフル対応させつつ、初期 UI プリセットは実務定番へ適正に絞る（その他サイズはプロパティパネルの数値入力＋将来段階拡張で対応）：

- **システムキッチン**:
  - I型: `2100×650` / `2550×650(最標準)` / `2700×650`（H850）
  - ペニンシュラ: `2550×970(標準)`（H850）
  - アイランド: `2550×970(標準)`（H850）
  - L型: `2550×1800 (D650, 右折れ/左折れ選択可)`（H850）
  - II型: `1800×650 × 2列 (通路 950mm)`（H850）
- **洗面化粧台 & 洗濯機パン**:
  - 洗面化粧台: `600×500` / `750×500(最標準)` / `900×550` / `1200×550(ワイド)`（H800）
  - 洗濯機パン: `640×640(標準)` / `740×640(ドラム式大型)`
- **トイレ**:
  - タンクあり: `400×760×900mm`
  - タンクレス: `380×670×550mm`（＋任意で側面手洗いカウンター `180×800mm`）
- **浴室（ユニットバス）**:
  - `1616`（`1600×800` 標準）/ `1620`（`1600×850` ゆったり）× `H550mm`

### 3.3 明示配置（永続）＋未配置部屋の自動フォールバック算出
- 明示的な `Floor.fixtures` がある部屋はその永続データを描画・検証対象とする。
- 未配置の部屋に対しては `hap-geometry::fixture::compute_default_room_fixtures(floor, room)` がドア開閉軌跡非干渉の壁面へ標準プリセットを自動算出（`is_auto_placed: true`）し、UI で種類・サイズを変更した瞬間に `PatchOp::AddFixture` で永続化する。

### 3.4 Milestone 2（3D モデリング・設備表）への備え
- 今回 3D メッシュ自体は生成しないが、`Fixture` に `origin`（背面左端）・`facing`・`width/depth/height/elevation`・`l_turn_side`・`aisle_width_mm`・`spec`・`preset_id` を一意復元可能に永続化するため、Milestone 2 の Godot `live-scene.json` 連携・設備表へ破壊的変更ゼロで接続できる。

### 3.5 主要家具スケール視覚ガイド（`crates/hap-geometry/src/furniture.rs`・スコア/診断非連動）
LDK や居室のサイズ感を人間が図面上で直感確認するための **視覚ガイド専用（Read-Only DTO）** として算出する。
- **重要（誤検知防止）**: 家具ガイドの配置成否は **`hap-validator` の診断や `PlanQualityScore` へ一切連動させない**（居室の整形有効スペース評価は [03 §2 `PLAN-009`](./03-static-circulation-and-stair-validation.md) の純幾何・最大内接矩形チェックへ責務分離する）。
- 対象と標準寸法（部屋の最大内接軸平行矩形内にシンプルに配置）：
  - `Living`（LDK）: 4 人掛けダイニング `1500×850mm` ＋ 3 人掛けソファ `2000×900mm` ＋ ローテーブル `1000×500mm`
  - `Bedroom`（主寝室：面積 `>= 7.5畳` または名称に `主寝室`）: ダブルベッド `1400×2000mm`
  - `Bedroom`（子ども室・洋室）: シングルベッド `1000×2000mm` ＋ 学習机 `1000×600mm`

---

## 4. 階段・バルコニー面積集計整合（`hap-estimator` & `hap-validator` `SITE-*`・Slice B-1）

### 4.1 現行コード実態と移行方針
- **現行事実**: 現行の `crates/hap-validator/src/document.rs`（L90〜104）および `crates/hap-estimator/src/lib.rs`（L102〜112）は、`RoomKind::Balcony` を除外せず **100% 延床面積・建築面積へ算入** している。また `floor.stairs` は集計対象外である。
- **後方互換・移行方針**:
  - `ValidationProfile::CoreGeometryOnly`（既存テスト `phase1_tests` / `phase3_tests`）は既存挙動を完全維持する。
  - 拡張プロファイル（`BlueprintFull` / `IncrementalPatch` / `HumanDraft`）および `hap-estimator` の建築基準法準拠算出（新テスト追加＋必要に応じ既存バルコニー未含有テストは無影響であることを確認）で以下の算入ルールを適用する。

### 4.2 建築基準法準拠の面積算入ルール（建ぺい率 1m vs 容積率 2m 分離）
`crates/hap-validator/src/site.rs` および `crates/hap-estimator/src/lib.rs` で **共通の面積算出関数（`compute_floor_legal_areas`）** を共用し、表示値（ステータスバー `SiteRatioSummaryDto`）と違反判定（`SITE-003/004`）の乖離をゼロにする。

1. **階段床面積の算入（二重計上防止）**:
   - 各階 `floor` で `stair.from_floor == floor.id` の階段について、同一階の非吹抜 `Room` と重複しない **階段純面積のみ** を建築面積・延床面積・概算へ算入する（部屋内包階段 `sample_two_story_house()` での二重計上を完全防止）。
2. **バルコニー面積の算入（建ぺい率 1m 控除・容積率 2m 控除・インナーバルコニー分離）**:
   - **開放性判定（簡易近似の前提明記）**: バルコニー外周辺のうち室内側（非吹抜部屋/外壁と共有しない外気側）の開放辺数を数え、**外気開放辺が 1 辺のみ（三方壁囲い＝インナーバルコニー相当）** の場合は開放性なしとして **建築面積・延床面積とも 100% 算入** とする（屋根庇形状などの厳密条件は本ソフト簡易判定の対象外である旨を注記）。
   - **出幅（奥行 `proj_mm`）の幾何定義**: バルコニー矩形（L 字時は各構成矩形）において、室内側外壁に接する辺から対向する外気先端辺までの直交距離を `proj_mm` とする。
   - **延床面積（容積率・昭和61年建設省通達）**: 開放バルコニーで `proj_mm <= 2000mm` は **不算入（0）**、`proj_mm > 2000mm` は **`(proj_mm - 2000) / proj_mm` 割合分（先端から 2m 控除後の超過面積）を延床面積へ算入** する。
   - **建築面積（建ぺい率・施行令第2条第1項第2号）**: 開放バルコニーで `proj_mm <= 1000mm` は **不算入（0）**、`proj_mm > 1000mm` は **`(proj_mm - 1000) / proj_mm` 割合分（先端から 1m 後退後の超過面積）を建築面積へ算入** する。
   - **施工面積（`hap-estimator` 概算）**: バルコニーのうち **延床面積不算入分のみ** `void_area_factor`（既定 0.5）を掛けて施工面積へ加算する（延床算入済みの 2m 超過分・インナーバルコニーは 1.0 倍で既に `floor_area_m2` に含まれるため二重計上しない）。
3. `hap-estimator::FloorEstimate` へ `#[serde(default)] pub stair_area_m2: f64`, `#[serde(default)] pub balcony_floor_taxable_m2: f64`, `#[serde(default)] pub balcony_building_taxable_m2: f64` を追加する。
