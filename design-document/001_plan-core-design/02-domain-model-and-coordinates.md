# 02. ドメインデータモデルと座標系（Phase 0〜2 対象）

本書は `hap-model` クレートに実装する座標系・ID 体系・建築単一データモデル（`ProjectDocument`）およびロック継承仕様を定義する。

---

## 1. 座標系・単位・モジュール規約

### 1.1 座標軸定義（右手系）
3D ビューワー（Godot 等）および立面図・配置図との整合性を保つため、全体座標系を以下で統一する。

| 軸 | 方向（基準配置） | 単位・型 | 備考 |
| :--- | :--- | :--- | :--- |
| **+X** | 東方向（画面右） | `Mm(i64)` | 1 単位 = 1 ミリメートル |
| **+Y** | 北方向（画面上） | `Mm(i64)` | 敷地ポリゴン・間取り平面座標 |
| **+Z** | 鉛直上方向（高さ） | `Mm(i64)` | GL（地盤面）= `0mm` を基準とする絶対高さ・各階 FL |

- 真北方向は `Site.north_azimuth_deg: f64`（`0.0 <= deg < 360.0`、座標系の +Y 軸を 0° とした真北方向の時計回り角度）として明示保持し、日照シミュレーションや方位表示に用いる。
- **中間演算のオーバーフロー防止**: 座標差や外積の乗算はすべて `i128` へ昇格して演算し、100m 規模の敷地（`100_000 mm`）でも安全に判定する。

### 1.2 基本型・モジュール補助
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mm(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point2 {
    pub x: Mm,
    pub y: Mm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point3 {
    pub x: Mm,
    pub y: Mm,
    pub z: Mm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModuleGrid {
    Shaku910,       // 910mm（尺モジュール）
    Meter1000,      // 1000mm（メーターモジュール）
    Custom { pitch: Mm },
}
```

---

## 2. 型安全 ID 体系と厳格デシリアライズ

### 2.1 Newtype ID
壁 ID と部屋 ID の取り違えをコンパイル時に防ぐため、すべて個別 Newtype（内部値は UUID v4/v7）とし、`PluginId` は小文字英数字・ハイフン・アンダースコアのみの検証済み文字列とする。

- `ProjectId`, `FloorId`, `RoomId`, `WallId`, `ColumnId`, `OpeningId`, `StairId`, `MaterialRefId`, `PluginId`

### 2.2 厳格スキーマ規約（`#[serde(deny_unknown_fields)]`）
[アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) 第3章「厳格なスキーマと拒否ルール」に従い、`hap-model` の全構造体・列挙型へ `#[serde(deny_unknown_fields)]` を付与する。LLM 生成 JSON や外部ファイルに未知フィールドが含まれる場合は即座にデシリアライズエラーとする。

---

## 3. ルートモデル `ProjectDocument` と構造詳細

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocument {
    pub schema_version: u32,          // 初期値: 1
    pub revision: u64,                // パッチ適用ごとに単調増加
    pub id: ProjectId,
    pub metadata: ProjectMetadata,
    pub site: Site,
    pub building: Building,
    pub locks: LockSet,
    /// プラグインごとの拡張領域（プラグインID名前空間ごとに分離）
    pub plugin_extensions: BTreeMap<PluginId, serde_json::Value>,
}
```

### 3.1 `ProjectMetadata` & `EstimateProfile`
- `name: String`（空文字不可）、`created_at_utc: String`、`updated_at_utc: String`
- `estimate_profile: EstimateProfile`（Phase 6 で使用：`grade: EstimateGrade`〔`LowCost` / `Standard` / `HighGrade`〕、`unit_price_override_jpy_per_tsubo: Option<u64>`、`void_area_factor: f64`〔例: 吹抜等の施工面積係数 `0.0..=1.0`〕）

### 3.2 `Site`（敷地・配置・法規制基礎）— Phase 1
| フィールド | 型 | 説明・制約 |
| :--- | :--- | :--- |
| `boundary` | `Vec<Point2>` | 敷地境界頂点（反時計回り・3点以上・閉合は先頭〜末尾自動接続） |
| `north_azimuth_deg` | `f64` | 真北方位角（`0.0 <= v < 360.0`） |
| `road_edges` | `Vec<RoadEdge>` | 接道する辺インデックス（`edge_index: usize`）と道路幅員（`width: Mm`）、セットバック要否 |
| `regulations` | `SiteRegulations` | 法規制条件（下記） |

**`SiteRegulations`**:
- `building_coverage_limit_percent: f64`（建ぺい率上限、例 `60.0`）
- `floor_area_ratio_limit_percent: f64`（容積率上限、例 `200.0`）
- `max_height: Option<Mm>`（絶対高さ制限、例 `10_000mm` / `12_000mm`）
- `north_slant: Option<SlantLimit>`（北側斜線・道路斜線基礎：`setback_height: Mm`, `slope_ratio: f64`）

### 3.3 `Building` & `ConstructionMethod` — Phase 2
- `building_footprint_offset: Point2`（敷地座標に対する建物原点の配置オフセット）
- `construction_method: ConstructionMethod`（`WoodPostAndBeam` 木造軸組 / `WoodTwoByFour` 2x4 / `LightSteel` 軽量鉄骨 / `Rc` RC造）
- `module_grid: ModuleGrid`
- `floors: Vec<Floor>`（`floor_index` 昇順：1階=`1`、2階=`2`、地下階対応用に `i32` 許容）
- `roof: Roof`

### 3.4 `Floor`（階）
| フィールド | 型 | 説明・制約 |
| :--- | :--- | :--- |
| `id` | `FloorId` | 一意識別子 |
| `floor_index` | `i32` | 階番号（1, 2, 3... / -1 は地下1階） |
| `name` | `String` | 表示名（例: `"1F"`, `"2F"`） |
| `fl_elevation` | `Mm` | GL からの床面高さ（1F 例: `450mm`） |
| `floor_height` | `Mm` | 階高（正値、例: `2_900mm`） |
| `default_ceiling_height` | `Mm` | 標準天井高（`0 < h <= floor_height`） |
| `rooms` | `Vec<Room>` | 部屋一覧 |
| `walls` | `Vec<Wall>` | 壁一覧 |
| `columns` | `Vec<Column>` | 柱一覧 |
| `openings` | `Vec<Opening>` | 建具（ドア・窓）一覧 |
| `stairs` | `Vec<Stair>` | 階段一覧 |

### 3.5 `Room`（部屋）
| フィールド | 型 | 説明・制約 |
| :--- | :--- | :--- |
| `id` | `RoomId` | 一意識別子 |
| `name` | `String` | 部屋名（例: `"LDK"`, `"主寝室"`） |
| `kind` | `RoomKind` | `Living`, `Kitchen`, `Bedroom`, `Bathroom`, `Toilet`, `Washroom`, `Entrance`, `Hallway`, `Storage`, `Balcony`, `Void`, `Other` |
| `polygon` | `Vec<Point2>` | 部屋境界ポリゴン（**壁芯基準**で統一、内法は壁厚から派生算出、3点以上） |
| `ceiling_height_override` | `Option<Mm>` | 折り上げ/折り下げ天井用の上書き高さ |
| `is_void` | `bool` | 吹抜フラグ（延床面積除外・概算係数適用） |
| `finish_ref_id` | `Option<MaterialRefId>` | Milestone 2 仕上表連携用参照 ID |
| `notes` | `String` | 施主メモ（AI プロンプト投入時はデータ扱いとし命令解釈しない） |

### 3.6 `Wall`（壁）
| フィールド | 型 | 説明・制約 |
| :--- | :--- | :--- |
| `id` | `WallId` | 一意識別子 |
| `start` / `end` | `Point2` | 始点・終点（`start != end`） |
| `thickness` | `Mm` | 壁厚（正値、例: `120mm` / `150mm`） |
| `height` | `Mm` | 壁高（正値、通常 `floor_height` または天井高） |
| `role` | `WallRole` | `Exterior`（外壁）/ `InteriorPartition`（間仕切） |
| `is_load_bearing` | `bool` | 耐力壁フラグ（Milestone 3 壁量計算の基礎属性） |
| `material_ref_id` | `Option<MaterialRefId>` | 3D / 仕上表用参照 ID |

### 3.7 `Column`（柱）
- `id: ColumnId`, `position: Point2`, `width: Mm`（例 `105` / `120`）, `depth: Mm`
- `kind: ColumnKind`（`Through` 通し柱 / `Post` 管柱）

### 3.8 `Opening`（建具：ドア・窓）
| フィールド | 型 | 説明・制約 |
| :--- | :--- | :--- |
| `id` | `OpeningId` | 一意識別子 |
| `wall_id` | `WallId` | 所属する壁 ID |
| `kind` | `OpeningKind` | `HingedDoor`（開き戸）/ `SlidingDoor`（引き戸）/ `DoubleDoor` / `Window` / `FixedWindow` |
| `offset_from_start` | `Mm` | 壁始点から開口中心または始端までの距離（仕様統一：**開口始端までの壁方向距離**、`>= 0`） |
| `width` | `Mm` | 開口幅（正値） |
| `height` | `Mm` | 開口高さ（正値） |
| `sill_height` | `Mm` | 下端高さ（ドア=`0mm`、腰窓=`800mm` 等、`>= 0`） |
| `swing_side` | `SwingSide` | `Left` / `Right`（壁始点→終点方向から見た左右側・勝手） |
| `swing_direction` | `SwingDirection` | `Pull` / `Push` / `SlidePositive` / `SlideNegative` / `None`（窓） |

### 3.9 `Stair`（階段）
- `id: StairId`, `kind: StairKind`（`Straight` 直線 / `LShaped` 折れ / `UShaped` 折返し）
- `footprint: Vec<Point2>`（階段占有平面領域ポリゴン）
- `width: Mm`, `step_count: u16`, `riser_height: Mm`, `tread_depth: Mm`
- `from_floor: FloorId`, `to_floor: FloorId`

### 3.10 `Roof`（屋根基礎データ）
- `kind: RoofKind`（`Gable` 切妻 / `Hip` 寄棟 / `Shed` 片流れ / `Flat` 陸屋根）
- `pitch_ratio_tenths: u32`（寸勾配：例 `35` = 3.5寸勾配、`Flat` は `0`）
- `eaves_overhang: Mm`（軒の出、例 `600mm`）
- `ridge_elevation: Mm`（最高高さ、斜線・高さ制限チェックに使用）
- `material_ref_id: Option<MaterialRefId>`

---

## 4. `LockSet` とロック継承ルール

AI の暴走防止のため、部材単位（Properties 欄）・部屋単位・階単位の 3 レベルでロックを管理する。

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockSet {
    pub locked_floors: BTreeSet<FloorId>,
    pub locked_rooms: BTreeSet<RoomId>,
    pub locked_walls: BTreeSet<WallId>,
    pub locked_columns: BTreeSet<ColumnId>,
    pub locked_openings: BTreeSet<OpeningId>,
    pub locked_stairs: BTreeSet<StairId>,
    pub site_locked: bool,
    pub roof_locked: bool,
}
```

### ロック継承ルール（決定論的解決）
1. **階ロック (`locked_floors`)**: 指定階に属するすべての部屋・壁・柱・建具・階段はロック対象とみなす。
2. **部屋ロック (`locked_rooms`)**: 指定部屋自体の変更に加え、その部屋の境界線上に一致・接続する壁（共有壁を含む）およびその壁に属する建具の変更もロック対象とみなす。
3. **部材ロック**: 個別の `WallId` / `ColumnId` / `OpeningId` / `StairId` が指定されている場合、該当部材（および壁ロック時はその壁に所属する建具）の変更をロック対象とみなす。
4. **ロック解除の権限**: ロックの ON/OFF 変更は `ChangeSource::Human` のみに許可され、`ChangeSource::AiProposal` によるロック解除は `hap-engine` が即座に拒否する。

---

## 5. Phase 0〜2 テストケース一覧

| ID | 対象 Phase | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-M01` | Phase 0 | 正常系 | `Mm(910) + Mm(910) == Mm(1820)`、型安全 ID の JSON 往復一致 |
| `T-M02` | Phase 0 | 異常系 | `Point2` に未知フィールド `{"x":0,"y":0,"z":0}` を渡すと `serde` デシリアライズ失敗 |
| `T-M03` | Phase 1 | 境界値 | `north_azimuth_deg` が `0.0` で成功、`360.0` や `-0.1` でバリデーションエラー |
| `T-M04` | Phase 2 | 正常系 | 2階建て標準木造住宅フィクスチャの生成・JSON 往復が完全一致 |
| `T-M05` | Phase 2 | 異常系 | `floor_height = 0` や `Opening.width = -100` が不変条件検証で拒否 |
| `T-M06` | Phase 2 | ロック継承 | 1F を `locked_floors` に追加すると 1F 内の部屋・壁・建具すべてが `is_effectively_locked == true` |
| `T-M07` | Phase 2 | ロック継承 | 部屋 A をロックすると部屋 A 境界上の壁と所属ドアがロック判定され、無関係な部屋 B の内部壁は非ロック |
| `T-M08` | Phase 2 | 拡張スロット | `plugin_extensions` に複数プラグインIDのJSONを格納して往復保持できること |
