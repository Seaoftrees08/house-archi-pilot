# 02. 階段モデル・5種コーナー幾何エンジン・住宅設備モデル(M2対応)・面積集計整合設計

本書は、Phase 1（`hap-model`, `hap-geometry`, `hap-storage`, `hap-estimator`）の詳細仕様を定める。

---

## 1. `hap-model` 階段モデル拡張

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
| **L字・3段回り** | `LShaped` | `Winder3Per90` | `2P × 2P`〜`2P × 3P` | 省スペース（内側 300mm 位置踏面に注意） |
| **U字・1枚踊り場** | `UShaped` | `FlatLanding` | `2P × 3P` (1820×2730) | 最高安全性・標準ゆとりプラン |
| **U字・2分割踊り場** | `UShaped` | `SplitLanding2` | `2P × 2.5P`〜`2P × 3P` | 三角段ゼロで 1 段稼げる実務人気型 |
| **U字・4段回り** | `UShaped` | `Winder2Per90` | `2P × 2P`〜`2P × 2.5P` | 1坪折り返しの標準バランス型（45°×2コーナー） |
| **U字・6段回り** | `UShaped` | `Winder3Per90` | `2P × 2P` (1820×1820) | 1坪に緩やか勾配（15〜16段）を収める定番 |

### 1.2 `Stair` 構造体拡張（後方互換維持）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stair {
    pub id: StairId,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub width: Mm,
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

## 2. 階段 2D 建築ジオメトリ算出エンジン（`crates/hap-geometry/src/stair.rs`）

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
    pub horizontal_run_mm: i64,
    /// 回り段の「狭い方の端から 300mm 位置」における最小実測踏面（mm、回り段なし時は None）。
    pub min_winder_tread_at_300mm: Option<i64>,
}
```

### 2.2 5 種コーナー構成の幾何算出仕様
- **未指定時フォールバック**: `entry_side == None` の旧データは AABB 長辺と `kind` から決定論推論。
- **`Straight` + `FlatLanding` / `MidLanding`**: 進行軸を均等分割し、高さ `1300mm` 相当へ約 65° 斜め切断線を配置。`MidLanding` 時は中央に幅 `W` の平場踊り場を挿入。
- **`UShaped`（2 レーン幅 `W_flight = perp_span / 2`）**:
  - `entry_opening_edge`: 進入レーン側半幅、`exit_opening_edge`: 到達レーン側半幅、`center_divider`: 折り返し中心仕切り線。
  - `FlatLanding`（1枚踊り場）/ `SplitLanding2`（中央 1 段差の 2 分割踊り場）/ `Winder2Per90`（45°×2 の 4 段回り）/ `Winder3Per90`（30°/60°×2 の 6 段回り）をすべて整数座標 `Point2` で決定論生成。
- **`LShaped`（直交 2 辺）**:
  - `FlatLanding`（正方形踊り場）/ `Winder2Per90`（45° 2 段回り）/ `Winder3Per90`（30°/60° 3 段回り）。
- **回り段 300mm 位置の踏面実測（建築基準法施行令第23条）**:
  - 内隅から `300mm` 位置における隣接段板線間の距離を算出し最小値を `min_winder_tread_at_300mm` へ出力（目安：45° 2段回り ≈ 230mm、30° 3段回り ≈ 155mm）。
- **`recommended_stair_dimensions(floor_height, kind, footprint, corner_style)`**: 蹴上 190〜215mm 目標・踏面 210〜240mm 目標で推奨段数・蹴上・踏面を算出。

---

## 3. 主要住宅設備モデル & 自動配置エンジン（Milestone 2 3D モデリング対応設計）

### 3.1 `hap-model` 設備永続モデル（`crates/hap-model/src/document.rs` / `id.rs`）

大きさ比較の 2D 図面表示だけでなく、**Milestone 2（Godot 3D 内見・立面/断面・仕上表・設備表）へ破壊的変更ゼロで直結** させるため、設備仕様と 3D 寸法を `hap-model` に正式定義する。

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
    /// タンクあり（標準：奥行 750〜800mm、背面タンク形状）
    #[default]
    Tanked,
    /// タンクレス（一体型：奥行 650〜700mm）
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secondary_length_mm: Option<Mm>,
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
    pub origin: Point2,
    pub facing: CardinalSide,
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

### 3.2 主要メーカー標準サイズ・プリセットカタログ（`crates/hap-geometry/src/fixture.rs`）

LIXIL / TOTO / クリナップ / パナソニック等の国内主要メーカー規格に基づく標準プリセット群を Rust Core に定義する。

- **システムキッチン**:
  - I型: `1800 / 2100 / 2250 / 2550(最標準) / 2700 × 650 × 850mm`
  - ペニンシュラ: `2550×750`（スリム対面）/ `2550×970(標準)` / `2700×970 × 850mm`
  - アイランド: `2550×970(標準)` / `2700×970 × 850mm`
  - L型: `2550×1800 (D650) × 850mm`
  - II型（セパレート）: `1800×650 × 2列`（通路 `950mm`）× `850mm`
- **洗面化粧台 & 洗濯機パン**:
  - 洗面化粧台: `500×400`（セカンド/ただいま手洗い）/ `600×500` / `750×500(最標準)` / `900×550` / `1000×550` / `1200×550`（ワイド）/ `1650×550`（ダブルボウル）× `H800mm`
  - 洗濯機パン: `640×640(標準)` / `740×640`（ドラム式大型）/ `800×640`（ワイド）
- **トイレ**:
  - タンクあり: `400×760×900mm`
  - タンクレス: `380×670×550mm`（＋任意で側面手洗いカウンター `180×800mm`）
- **浴室（ユニットバス）**:
  - `1216`（`1200×750`）/ `1616`（`1600×800` 標準）/ `1620`（`1600×850`）/ `1624`（`1600×900`）× `H550mm`

### 3.3 明示配置（永続）＋未配置部屋の自動フォールバック算出
- 明示的な `Floor.fixtures` がある部屋はその永続データを描画・検証対象とする。
- 未配置の部屋に対しては `hap-geometry::fixture::compute_default_room_fixtures(floor, room)` がドア開閉軌跡非干渉の壁面へ標準プリセットを自動算出（`is_auto_placed: true`）し、UI で種類・サイズを変更した瞬間に `PatchOp::AddFixture` で永続化する。

### 3.4 Milestone 2（3D モデリング・設備表）への備え
- 今回 3D メッシュ自体は生成しないが、`Fixture` に 3D 必須パラメータ（`origin`, `facing`, `width`, `depth`, `height`, `elevation`, `spec`, `preset_id`）を正規化永続化するため、Milestone 2 の Godot `live-scene.json` 連携・設備表へ破壊的変更ゼロで接続できる。

### 3.5 主要家具スケール目安ガイド算出エンジン（`crates/hap-geometry/src/furniture.rs`）
LDK や居室（子ども室・主寝室）の広さ・形状（L字の食い込み等）が実生活で家具を収められるか直感判断できるよう、Rust Core 側で **家具スケール目安ガイド** を決定論的に自動算出する（永続エンティティではなく Read-Only ガイド DTO、将来 Milestone 2 で永続 `Furniture` へ拡張可能）。

| 対象部屋判定 | 家具ガイド種別（`FurnitureGuideKind`） | 標準寸法（W × D mm） | 配置ルール（ドア軌跡非干渉・通路 600mm 優先） |
| :--- | :--- | :---: | :--- |
| `RoomKind::Living`（LDK / リビング） | `DiningTable4` ＋ `Sofa3Seater` ＋ `LowTable` | ダイニング **`1500 × 850`**（椅子引き代含む目安 `2100×1850`）<br>3人掛けソファ **`2000 × 900`**<br>ローテーブル **`1000 × 500`** | キッチン近傍へダイニング、採光側・開放領域へソファ＋ローテーブルを最大内接矩形内に配置（狭小時は 2 人掛け `1500×800` 等へ縮小） |
| `RoomKind::Bedroom`（主寝室：面積 `>= 7.5畳` または名称に `主寝室`） | `DoubleBed`（または余裕時 `TwinBeds`） | ダブル **`1400 × 2000`**<br>（シングル×2 時は `1000×2000 × 2`） | 窓下を避けつつ最長無開口壁へヘッドボードを壁付け（周囲通路 `>= 600mm` 確保を優先） |
| `RoomKind::Bedroom`（子ども室・洋室） | `SingleBed` ＋ `StudyDesk` | シングルベッド **`1000 × 2000`**<br>学習机/デスク **`1000 × 600`** | 無開口壁へベッド・窓際または別壁へデスクを配置。収まらない場合は `fits_comfortably: false` フラグを付与し `PLAN-009` / レビュー AI へ通知 |

- 算出型: `FurnitureGuide2D { room_id, kind, rect: [Point2; 4], facing: CardinalSide, width_mm, depth_mm, label, fits_comfortably: bool }`。

---

## 4. 面積集計整合（`hap-estimator` & `hap-validator` `SITE-*`）

1. **階段床面積の算入（二重計上防止）**:
   - 各階 `floor` で `stair.from_floor == floor.id` の階段について、同一階の非吹抜 `Room` と重複しない **階段純面積のみ** を延床面積・建築面積・概算へ算入する（部屋内包階段 `sample_two_story_house()` での二重計上を防止し、既存 `phase3_tests` / `phase6_tests` 完全無破壊を維持）。
2. **バルコニー出幅 2m 超の床面積算入（建築基準法・昭和61年通達整合）**:
   - `RoomKind::Balcony` のうち、室内側外壁からの出幅（奥行）が **`2000mm`（2m）以内** の部分は床面積不算入（施工面積のみ扱い可）。
   - **出幅 `> 2000mm` の場合、先端から `2000mm` を控除した超過面積分** を `SITE-*`（容積率・延床面積）および `hap-estimator` の床面積へ正しく算入する（`LAW-001` と連動）。
3. `hap-estimator::FloorEstimate` へ `#[serde(default)] pub stair_area_m2: f64` および `#[serde(default)] pub balcony_taxable_area_m2: f64` を追加する。
