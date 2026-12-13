# 02. 初期 1F 生成と Core / ViewModel 拡張設計（Phase 14 対象）

本書は、起動直後に手動描画できない致命的バグの解消、および Properties・2D キャンバス・階段/削除/階管理に必要な Rust Core・`ViewModel`・`patchBuilder.ts` の拡張仕様を定める。

---

## 1. 初期プロジェクト `starter_project` 設計

### 1.1 背景と課題
現在 `hap_app_api::AppController::new_empty` および `UiCommand::NewProject` は `hap_model::fixtures::empty_project(name, grid)` を呼び出しているが、`empty_project` は `building.floors = vec![]` を返す。その結果、GUI 起動直後・新規作成直後は `active_floor_id` が `None` となり、`FloorplanCanvas` がポインター入力を無視して一切作図できない。

### 1.2 仕様
- **既存テスト互換の維持**: `hap_model::fixtures::empty_project` は既存の単体テスト（空フロア検証等）が依存しているため変更せず維持する。
- **`starter_project` の新設（`crates/hap-model/src/fixtures.rs`）**:
  - `pub fn starter_project(name: &str, grid: ModuleGrid) -> ProjectDocument` を追加する。
  - `empty_project(name, grid)` をベースに、標準の **1 階（`1F`）** を 1 階分だけ初期生成する：
    - `id`: `FloorId::new_v4()`
    - `floor_index`: `1`
    - `name`: `"1F".to_string()`
    - `fl_elevation`: `Mm(450)`（標準的な基礎高 GL+450mm）
    - `floor_height`: `Mm(2_900)`
    - `default_ceiling_height`: `Mm(2_400)`
    - `rooms / walls / columns / openings / stairs`: 空ベクタ
- **`AppController` への適用（`crates/hap-app-api/src/lib.rs`）**:
  - `AppController::new_empty` および `UiCommand::NewProject` で `starter_project` を使用する。
  - 初期化時および `NewProject` 実行時に `active_floor_id = doc.building.floors.first().map(|f| f.id)` により自動的に `1F` が選択状態になる。

---

## 2. `ViewModel` 拡張契約（Rust ↔ TypeScript）

Properties パネルで階・建物全体の立体/構造基礎データを生 JSON ではなくフォーム編集できるよう、以下の Read-Only DTO フィールドを追加する。

### 2.1 Rust 側（`crates/hap-app-api/src/lib.rs`）
1. `FloorViewDto` に `default_ceiling_height_mm: i64` を追加：
   ```rust
   pub struct FloorViewDto {
       pub id: String,
       pub floor_index: i32,
       pub name: String,
       pub fl_elevation_mm: i64,
       pub floor_height_mm: i64,
       pub default_ceiling_height_mm: i64, // 追加
       pub rooms: Vec<RoomViewDto>,
       pub walls: Vec<WallViewDto>,
       pub columns: Vec<ColumnViewDto>,
       pub openings: Vec<OpeningViewDto>,
       pub stairs: Vec<StairViewDto>,
       pub is_locked: bool,
   }
   ```
2. `WallViewDto` に `height_mm: i64` および `material_ref_id: Option<MaterialRefId>` を追加：
   ```rust
   pub struct WallViewDto {
       pub id: String,
       pub start: Point2,
       pub end: Point2,
       pub thickness_mm: i64,
       pub height_mm: i64,                        // 追加
       pub role: WallRole,
       pub is_load_bearing: bool,
       pub material_ref_id: Option<MaterialRefId>, // 追加
       pub is_locked: bool,
   }
   ```
   - これにより、壁端点ドラッグ確定時の `UpdateWall` 発行時に既存の壁高さや素材参照がデフォルト値で上書き消失するバグを防止する（`RoomViewDto` との対称性も確保）。
3. `PropertiesViewModel` に `construction_method: ConstructionMethod` を追加：
   ```rust
   pub struct PropertiesViewModel {
       pub project_name: String,
       pub revision: u64,
       pub module_grid: ModuleGrid,
       pub construction_method: ConstructionMethod, // 追加
       // ... 既存フィールド維持 ...
   }
   ```
- 既存通り `#[serde(deny_unknown_fields)]` を維持する。

### 2.2 TypeScript 側（`frontend/src/api/types.ts`）
- `FloorViewDto` に `default_ceiling_height_mm: number` を追加。
- `WallViewDto` に `height_mm: number` と `material_ref_id: string | null` を追加。
- `PropertiesViewModel` に `construction_method: ConstructionMethod` を追加。
- テスト用インメモリモッククライアント（`frontend/src/api/client.ts`）の初期 `ViewModel` / `NewProject` 応答も同様に `1F` 初期生成・新フィールド設定を行う。

---

## 3. `patchBuilder.ts` 拡張仕様（単一 `PatchBatch` 原則）

すべての手動編集・階管理・削除・階段配置は `frontend/src/canvas/patchBuilder.ts` に純粋なビルダー関数として集約し、操作確定時に **単一の `PatchBatch`（`source: "human"`, `idempotency_key: crypto.randomUUID()`）** のみを `ApplyHumanPatch` で送信する。

| ビルダー関数 | 発行する `PatchOp` | 仕様・補足 |
| :--- | :--- | :--- |
| `buildAddFloorBatch(existingFloors)` | `add_floor` | 既存階の最大 `floor_index + 1`（初期 0 なら `1`）、`name: "${nextIndex}F"`、`fl_elevation` は最上階の `fl_elevation_mm + floor_height_mm`（階がなければ `450`）、`floor_height: 2900`、`default_ceiling_height: 2400`。 |
| `buildRemoveFloorBatch(floorId, floors)` | (`remove_stair` +) `remove_floor` | 対象 `floorId` が他階の階段（`from_floor == floorId \|\| to_floor == floorId`）から参照されている場合、`check_reference_integrity` による `ReferenceIntegrityError` を防ぐため、事前確認ダイアログで参照階段の存在を明示する。承認時はロック中階段がないことを確認のうえ同一 `PatchBatch` 内で `remove_stair` → `remove_floor` の順に連動削除する（ロック中階段がある場合は削除拒否＆理由表示）。 |
| `buildRemoveSelectionBatch(sel, activeFloor)` | (`remove_opening` +) `remove_*` | `SelectedElementProperties` の種別に応じて削除 `PatchOp` を生成する。**壁削除時**は `ReferenceIntegrityError` を防ぐため、対象壁に紐づく建具（`opening.wall_id == wall.id`）を抽出し、ロック中の建具が含まれる場合は削除不可（エラー通知／ボタン無効化）とする。ロックがなければ同一 `PatchBatch` 内で `remove_opening`（紐づく全建具）→ `remove_wall` の順にまとめて発行する。 |
| `buildAddStairBatch(floorId, p0, p1, kind, toFloorId)` | `add_stair` | ドラッグ矩形から 4 頂点 `footprint`（CCW）、幅（`min(dx, dy)` または最小 750mm）、`step_count: 14`, `riser_height: 207`, `tread_depth: 220`, `from_floor: floorId`, `to_floor: toFloorId` を生成。 |
| `buildAddRoomWithWallsBatch(floorId, p0, p1, preset, floorHeightMm, existingWalls, includeWalls)` | `add_room` (+ 最大 4 件の `add_wall`) | `includeWalls == true` の場合、矩形の 4 辺について既存壁 `existingWalls` と同一始点/終点（逆向き含む）の壁が存在しない辺のみ `add_wall` を生成し、`add_room` と同一 `PatchBatch` に含める（1 回の Undo で部屋＋壁をまとめて戻せる）。 |

---

## 4. 「薄い UI」禁止事項チェックリスト（Phase 14〜17 共通）

- [ ] 延床面積・坪数・概算金額をフロントエンドで計算しない（必ず `ViewModel.estimate.summary` および Core の計算値のみを表示。部屋ラベルの面積表示も Core 計算または単純なポリゴン表示補助に留め、概算・法規判定の正本にしない）。
- [ ] 建ぺい率・容積率・高さ制限の合否判定をフロントエンドに書かない（必ず `ViewModel.diagnostics` を表示）。
- [ ] 階・部屋・壁・建具のロック継承解決をフロントエンドで行わない（必ず `is_locked` / `is_effectively_locked` を参照）。
- [ ] Undo/Redo 履歴やモデル正本をフロントエンドで保持しない（常に Rust `PatchEngine` の結果を `ViewModel` として受け取る）。
- [ ] `PatchOp` の直接モデル適用を行わず、すべて `ApplyHumanPatch` 経由で Core の不変条件検証を通す。
