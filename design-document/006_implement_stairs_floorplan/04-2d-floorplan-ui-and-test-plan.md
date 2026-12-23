# 04. ViewModel 拡張・2D 建築図面（階段・開口・主要設備・動線）・UI統合・テスト計画

本書は、Phase 4（`hap-app-api`, `frontend`, 2 層 Evals・テスト拡充）の詳細仕様を定める。
フロントエンドに階段・開口・設備・動線の計算ロジックを持たせず、すべて Rust Core から Read-Only ViewModel 経由で供給し、Milestone 1.5b 実装済みの `DesignBriefPanel.tsx` 等へ重複なく統合する。

---

## 1. `hap-app-api` ViewModel 契約拡張（`crates/hap-app-api/src/lib.rs`）

### 1.1 階段 ViewModel（`StairViewDto` / `IncomingStairViewDto`）
- `StairGeometryViewDto`: `resolved_entry_side`, `resolved_exit_side`, `tread_lines`, `landing_polygons`, `walk_path`, `lower_walk_path`, `cut_line`, `up_label_pos`, `dn_label_pos`, `entry_opening_edge`, `exit_opening_edge`, `upper_guardrail_edges`, `center_divider`, `min_winder_tread_at_300mm`。
- `StairViewDto`: `entry_side`, `exit_side`, `turn_direction`, `corner_style`, `geometry: StairGeometryViewDto` を追加。
- `FloorViewDto`: `incoming_stairs: Vec<IncomingStairViewDto>`（当該階が `to_floor` である下階階段の投影 DTO）を追加。

### 1.2 開口部 ViewModel 拡張（`OpeningViewDto`）
- `OpeningSemanticRole`: `EntranceDoor` / `ServiceDoor` / `InteriorDoor` / `SweepWindow` / `WaistWindow` / `HighSideWindow` / `FixedWindow`。
- `OpeningViewDto` 追加フィールド: `wall_role`, `wall_thickness_mm`, `semantic_role`, `exterior_normal_x1000: Option<Point2>`。

### 1.3 主要住宅設備 ViewModel（`FixtureViewDto`）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureViewDto {
    pub id: String,
    pub room_id: Option<String>,
    pub name: String,
    pub spec: FixtureSpec,
    /// 外形ポリゴン（I型/ペニンシュラ/アイランド等は 4 頂点、L型は 6 頂点、mm 座標）。
    pub polygon: Vec<Point2>,
    /// II型背面列・背面カップボード・手洗いカウンター等の副矩形群。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary_polygons: Vec<Vec<Point2>>,
    pub facing: CardinalSide,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub height_mm: i64,
    pub preset_id: Option<String>,
    pub is_auto_placed: bool,
    pub is_locked: bool,
}
```
- `FloorViewDto` に `fixtures: Vec<FixtureViewDto>` を追加。
- `SelectionTarget` / `SelectedElementProperties` に `Fixture` を追加。

### 1.4 動線オーバーレイ & 動線方針 ViewModel
- `FloorplanViewModel.circulation: CirculationOverlayDto`（`edges`, `blocked_points`, `unreachable_room_ids`, `lifestyle_goal_results`）。
- `PropertiesViewModel.circulation_preferences: CirculationPreferences`（既存 `DesignBriefPanel.tsx` 内の動線方針セクションと同期）。
- `PatchOp::UpdateCirculationPreferences` 経由の `ApplyHumanPatch`（人間編集時は即時適用＋Undo/Redo、AI 提案時は既存の `WaitingForApproval` 承認カードを通過）。

---

## 2. 2D 建築図面描画仕様（`frontend/src/canvas/FloorplanCanvas.tsx`）

### 2.1 下階（1F）の階段描画 & 上階（2F）の投影描画
- **1F（`displayFloor.stairs`）**: 外枠（選択青・警告赤）、踊り場背景塗り、`tread_lines`（`is_above_cut` で実線/破線切替）、`center_divider`（U字中仕切り）、`cut_line`（斜め二重切断線）、`lower_walk_path` 矢印＋`UP` テキスト、段数・プリセット名・🔒アイコン。5 種コーナーすべて Core 算出座標をそのまま描画。
- **2F（`displayFloor.incoming_stairs`）**: `Void` ハッチ上に全段板実線・踊り場・中仕切り・逆向き経路矢印＋`DN` ラベル・降り口以外の落下防止手すり強調線（`upper_guardrail_edges`）を描画。クリック選択対応。

### 2.2 窓・玄関ドア・勝手口・室内ドアの建築図面描画（Layer 6 全面刷新）
1. **壁の欠き込み（開口抜き）**: 開口区間 `[start, end]` に壁厚相当の背景色（`#0f172a`）矩形を描画して壁線を途切れさせ、両端に枠小線（ジャム）を描画。
2. **玄関ドア（`EntranceDoor`）**: アンバー（`#f59e0b`）厚め扉線＋開閉扇形＋屋外側に **玄関アプローチ三角矢印（内向き）＆ `玄関` バッジ**。
3. **勝手口ドア（`ServiceDoor`）**: 外壁欠き込み＋ドア枠＋開閉軌跡＋屋外側小ステップ矩形＆小矢印。
4. **室内ドア（`InteriorDoor`）**: 壁欠き込み＋両端枠＋扉板（実線）＋開閉軌跡（片開き/両開き 90° 弧、引き戸は枠平行戸板＋スライド矢印）。
5. **窓（4 種の描き分け）**:
   - **掃き出し窓（`SweepWindow`）**: 壁欠き込み＋シアン枠＋**段違い二重ガラス線（引き違いサッシ）**＋屋外側掃き出しガイド線。
   - **腰高窓（`WaistWindow`）**: 壁欠き込み＋枠＋平行二重細線。
   - **高窓（`HighSideWindow`）**: 破線サッシ＋`H` 注記。
   - **FIX 窓（`FixedWindow`）**: 壁欠き込み＋枠＋中央単一太線。
6. **選択・エラーハイライト**: 選択時青・診断ハイライト時赤で開口枠を強調。

### 2.3 主要住宅設備シンボルの 2D 描画（Layer 3.5：`showFixtures` 既定 ON）
- **システムキッチン（5 形状）**: I型・ペニンシュラ・アイランド（シンク＋3口コンロ、対面カウンター強調、任意で背面カップボード）、L型（6頂点ポリゴン）、II型（2列平行＋通路）。
- **トイレ（タンクあり vs タンクレス）**: タンクあり（背面独立タンク矩形＋便座楕円、`400×760mm`）vs タンクレス（一体型スリム楕円、`380×670mm`）＋任意で側面手洗いカウンター。
- **洗面化粧台 & 洗濯機**: 化粧台矩形（`500`〜`1650mm` 実寸、ダブルボウルはボウル 2 個）＋洗濯機防水パン（`640×640` / `740×640` / `800×640`、ドラム式は前面ドア弧線＋`W` 記号）。
- **浴室（浴槽）**: ユニットバス規格（`1216` / `1616` / `1620` / `1624`）に応じた二重矩形浴槽＋洗い場領域。

---

## 3. 手動編集 UX & 既存 UI 統合

### 3.1 階段編集（`LeftSidebar.tsx`, `PropertiesPanel.tsx`, `FloorplanCanvas.tsx`）
- 左サイドバー「パーツ」タブ：実務 9 プリセット（直/中踊り場、L字 踊り場/2段/3段回り、U字 踊り場/2分割/4段/6段回り）＋上がり口方位・回り方向セレクタ。
- プロパティパネル：上がり口/降り口/回り方向/コーナー種別、`90°回転`、`昇降反転`、`階高から段数・蹴上を自動計算`。
- 2D キャンバス直接操作：階段ドラッグ移動・リサイズ時に座標一致する到達階未ロック `Void` 部屋を同一 `PatchBatch` で連動更新。

### 3.2 住宅設備の主要メーカー標準プリセット選択 UI（`PropertiesPanel.tsx`, `LeftSidebar.tsx`）
- 2D 図面上の設備クリック（または部屋選択時の「この部屋の設備」）から、キッチン 5 形状×標準サイズ、洗面台標準間口＋洗濯機パン、トイレ（タンクあり/タンクレス＋手洗い）、浴室（`1216`〜`1624`）をワンクリック切替・回転・移動可能にする。
- 自動配置プレビュー（`is_auto_placed == true`）の設備を変更した瞬間に `PatchOp::AddFixture` で永続化。

### 3.3 既存 `DesignBriefPanel.tsx` への動線方針統合 & ツールバー・診断パネル
- **既存 `frontend/src/panels/DesignBriefPanel.tsx`（M1.5b 実装済み・左サイドバー「設計方針」タブ）内に「動線方針・生活動線」セクションを統合**（新規タブを増やさない）：
  - チェックボックス：`浴室と洗面所の分離を許容する`（`allow_separate_bath_and_washroom`、`CIRC-003` 制御）
  - チェックボックス：`トイレの LDK 直結・寝室経由をエラー扱いとする`（`strict_toilet_isolation`、`CIRC-005` 制御）
  - AI が動的提案・登録した **生活動線シナリオ一覧（`lifestyle_goals`）** の閲覧・重要度切替（必須 / 推奨）・削除・手動追加。
- **`TopToolbar.tsx`**: `設備表示` トグル（既定 **ON**）、`動線表示` トグル（既定 **OFF**）。
- **`DiagnosticsPanel.tsx`**: 診断一覧に加え、生活動線シナリオ達成結果（経由室数・距離・経路名・未達理由）を表示。

---

## 4. テスト・検証計画

### 4.1 Rust Core テスト（ユニット・結合・決定論 Evals）
- `T-ST-01`（`hap-model` / `hap-storage`）: v1・v2 `.hap-savefile` → `SCHEMA_VERSION=3` 透過マイグレーション、`Stair` / `Fixture` / `CirculationPreferences` ラウンドトリップ。`schema_version=4` は `UnsupportedSchemaVersion`。
- `T-ST-02`（`hap-geometry`）: 階段 5 種コーナー幾何算出＆回り段 300mm 位置踏面実測、主要設備 4 カテゴリ（キッチン 5 形状・トイレ タンクあり/なし・洗面＋洗濯機・浴槽）の標準寸法・ドア非干渉自動配置。
- `T-ST-03`（`hap-estimator` / `hap-validator`）: 独立 1F 階段床面積の算入と部屋内包階段（`sample_two_story_house()`）の二重計上防止、バルコニー出幅 2m 超の超過面積算入。既存 `phase3_tests` / `phase6_tests` / `phase20` / `phase21` 完全無破壊。
- `T-ST-04`（`hap-validator`）: `STAIR-001`〜`003`、厳密 `STRUCT-003`、`LAW-001`（バルコニー 2m 超）・`LAW-002`（採光 1/7）・`PLAN-006`（子ども部屋公平性）・`PLAN-007`（目標坪数乖離）、`CIRC-001`〜`005`（玄関→全室アクセス必須、浴室洗面分離許容、扉必須、トイレ直結）、`evaluate_lifestyle_goals`（玄関→洗面、トイレ→洗面、車付近勝手口/掃き出し窓→パントリー）。
- `T-ST-05`（`hap-engine` / `hap-ai`）: `Fixture` / `CirculationPreferences` パッチ・ロック保護・非退行判定、Blueprint コンパイラ（5種コーナー・U字半幅開口・向き保存・掃き出し窓 `sill=0`）、Stage 2 動的動線提案、既存 `reviewer.rs::build_reviewer_input_report` への新メトリクス出力検証、決定論 Evals 追加。

### 4.2 Frontend テスト（Vitest：`phase22_stairs_and_floorplan.test.tsx`）
- 1F 階段・2F 投影階段、玄関ドア（壁欠き込み＋アプローチ矢印）・4 種窓の描き分け。
- キッチン 5 形状・トイレ（タンクあり vs タンクレス）・洗面台/洗濯機・浴槽の SVG 描画とプリセット変更パッチ発行。
- 既存 `DesignBriefPanel.tsx` 内の動線方針チェックボックス（浴室洗面分離許容）の `UpdateCirculationPreferences` 発行、および `設備表示` / `動線表示` トグル動作。
