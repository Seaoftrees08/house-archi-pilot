# 04. ViewModel 拡張・2D 建築図面（階段・開口・主要設備・動線）・UI統合・テスト計画

本書は、**Slice A**（差分プレビュー要約・前後切替・階切替セグメントボタン・選択連携・却下チップ）、**Slice B-1**（階段/開口 2D 描画・下階透かし・外周寸法線・ステータスバー法規比率）、**Slice B-2**（動線オーバーレイ・`DesignBriefPanel` 動線設定統合・診断平易化＆AI 修正依頼ボタン）、および **Slice B-3**（主要設備 UI/描画・家具スケール視覚ガイド）の詳細仕様を定める。

---

## 1. `hap-app-api` ViewModel 契約拡張（`crates/hap-app-api/src/lib.rs`）

### 1.1 階段 ViewModel（`StairViewDto` / `IncomingStairViewDto`・Slice B-1）
- `StairGeometryViewDto`: `resolved_entry_side`, `resolved_exit_side`, `tread_lines`, `landing_polygons`, `walk_path`, `lower_walk_path`, `cut_line`, `up_label_pos`, `dn_label_pos`, `entry_opening_edge`, `exit_opening_edge`, `upper_guardrail_edges`, `center_divider`, `straight_run_mm`, `straight_tread_count`, `min_winder_tread_at_300mm`。
- `StairViewDto`: `entry_side`, `exit_side`, `turn_direction`, `corner_style`, `geometry: StairGeometryViewDto` を追加。
- `FloorViewDto`: `incoming_stairs: Vec<IncomingStairViewDto>`（当該階が `to_floor` である下階階段の投影 DTO）を追加。

### 1.2 開口部 ViewModel 拡張 & `OpeningSemanticRole` 正本分類ルール（Slice B-1）
2D 描画・`CIRC-001`・`ExteriorSweepWindow` の判定を 100% 一致させ、クレート依存 DAG（`hap-validator` / `hap-app-api` → `hap-geometry`）をクリーンに保つため、以下の **決定論的分類関数（正本）を `hap-geometry` へ単一配置** し各層から共用する：

| `OpeningSemanticRole` | 決定論的分類条件（優先順） |
| :--- | :--- |
| **`EntranceDoor`** | `wall.role == Exterior` かつドア種（`HingedDoor \| SlidingDoor \| DoubleDoor`）かつ開口区間が `RoomKind::Entrance` ポリゴン辺と `>= 300mm` 重複 |
| **`ServiceDoor`** | `wall.role == Exterior` かつドア種（上記以外：勝手口・裏口） |
| **`InteriorDoor`** | `wall.role == InteriorPartition` かつドア種 |
| **`FixedWindow`** | `opening.kind == FixedWindow` |
| **`SweepWindow`** | `opening.kind == Window` かつ `sill_height <= 100mm` かつ `height >= 1800mm`（出入り可能） |
| **`HighSideWindow`** | `opening.kind == Window` かつ `sill_height >= 1500mm` |
| **`WaistWindow`** | 上記以外の `opening.kind == Window` |

- `OpeningViewDto` 追加フィールド: `wall_role`, `wall_thickness_mm`, `semantic_role`, `exterior_normal_x1000: Option<Point2>`。

### 1.3 主要住宅設備 & 家具スケール視覚ガイド ViewModel（Slice B-3）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureViewDto {
    pub id: String,
    pub room_id: Option<String>,
    pub name: String,
    pub spec: FixtureSpec,
    /// 外形ポリゴン（`Fixture.origin`〔背面左端〕と `facing`・`l_turn_side` から一意算出）。
    pub polygon: Vec<Point2>,
    /// II型背面列・背面カップボード（`aisle_width_mm` 離隔）・手洗いカウンター等の副矩形群。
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

/// 家具スケール視覚ガイド DTO（スコア・診断非連動の人間確認用ガイド）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurnitureGuideViewDto {
    pub room_id: String,
    pub kind: FurnitureGuideKind,
    pub polygon: Vec<Point2>,
    pub facing: CardinalSide,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub label: String,
}
```
- `FloorViewDto` に `fixtures: Vec<FixtureViewDto>`, `furniture_guides: Vec<FurnitureGuideViewDto>`, `outer_dimensions: Vec<DimensionLineViewDto>`（Slice B-1：建物外周 4 辺寸法線）を追加。
- `SelectionTarget` / `SelectedElementProperties` に `Fixture` を追加。

### 1.4 動線オーバーレイ・法規比率サマリ（配置先確定） & 動線方針 ViewModel
- **`SiteRatioSummaryDto`（Slice B-1・配置先確定）**: **`EstimateViewModel.site_ratios: Option<SiteRatioSummaryDto>`** に配置を確定する（`building_coverage_percent`, `building_coverage_limit_percent`, `floor_area_ratio_percent`, `floor_area_ratio_limit_percent`, `floor_tsubo_breakdown: Vec<{ floor_name, tsubo }>`）。算出ロジックは [02 §4.2](./02-stair-model-and-geometry-engine.md) の共通関数を `hap-validator`（`SITE-003/004`）と共用し、表示値と違反判定値の乖離をゼロにする。
- `FloorplanViewModel.circulation: CirculationOverlayDto`（Slice B-2：`edges`, `blocked_points`, `unreachable_room_ids`, `lifestyle_goal_results`）。
- `PropertiesViewModel.circulation_preferences: CirculationPreferences`（Slice B-2：既存 `DesignBriefPanel.tsx` 内の動線方針セクションと同期、`PatchOp::UpdateCirculationPreferences` 経由で Undo/Redo・承認制対応）。

### 1.5 意味のある差分プレビュー要約 ViewModel（`DiffSummaryDto`・Slice A）
`PendingAiDiffViewModel` へ以下を追加する：
- `designer_profile_id: Option<String>`（提案作成元モデル ID。[06 §4.1](./06-ai-model-settings-and-review-dialog.md) と連動）
- `summary: Option<DiffSummaryDto>`:
  - `room_area_changes: Vec<RoomAreaDeltaDto>`（例：`LDK: 15.0畳 → 18.0畳 (+3.0畳)`、追加・削除含む）
  - `total_tsubo_before` / `total_tsubo_after`
  - `score_before` / `score_after`（`PlanQualityScore` 総合点・主要変化軸）
  - `resolved_diagnostics_count` / `new_diagnostics_count`
  - `must_have_checks: Vec<RequirementCheckItem>`（Rust 確証済み / AI 未検証を分離した要望充足表）

---

## 2. 2D 建築図面描画仕様（`frontend/src/canvas/FloorplanCanvas.tsx`）

### 2.1 下階・上階・3 階建て重畳の階段描画（Slice B-1）
- **1F（`displayFloor.stairs`）**: 外枠（選択青・警告赤）、踊り場背景塗り、`tread_lines`（`is_above_cut` で実線/破線切替）、`center_divider`（U字中仕切り）、`cut_line`（斜め二重切断線）、`lower_walk_path` 矢印＋`UP` テキスト、段数・プリセット名・🔒アイコン。
- **到達階（`displayFloor.incoming_stairs`）**: `Void` ハッチ上に全段板実線・踊り場・中仕切り・逆向き経路矢印＋`DN` ラベル・降り口以外の落下防止手すり強調線（`upper_guardrail_edges`）を描画。クリック選択対応。
- **3 階建て（2F での上下階段重畳）の描画・選択規則**:
  - 描画順は **下層：`incoming_stairs`（1F→2F）→ 上層：`stairs`（2F→3F）** とする。
  - 両者の `footprint` が重複する場合、建築平面図標準に従い **2F `stairs` の切断線より手前側（下階到達側）は `incoming_stairs` の段板＋`DN` を実線表示、切断線より奥側（上階昇り側）は `stairs` の段板＋`UP` を表示** するよう Core の `StairGeometryViewDto`（またはクリップ領域）で整理する。
  - キャンバス上のクリック選択は **所属階の `stairs`（2F→3F）を優先** し、重畳している下階階段（1F→2F）は左サイドバーの「階層ツリー」から確実に選択できるようにする。

### 2.2 窓・玄関ドア・勝手口・室内ドアの建築図面描画（Layer 6 全面刷新・Slice B-1）
1. **壁の欠き込み（開口抜き）**: 開口区間 `[start, end]` に壁厚相当の背景色（`#0f172a`）矩形を描画して壁線を途切れさせ、両端に枠小線（ジャム）を描画。
2. **玄関ドア（`EntranceDoor`）**: アンバー（`#f59e0b`）厚め扉線＋開閉扇形＋屋外側に **玄関アプローチ三角矢印（内向き）＆ `玄関` バッジ**。
3. **勝手口ドア（`ServiceDoor`）**: 外壁欠き込み＋ドア枠＋開閉軌跡＋屋外側小ステップ矩形＆小矢印。
4. **室内ドア（`InteriorDoor`）**: 壁欠き込み＋両端枠＋扉板（実線）＋開閉軌跡（片開き/両開き 90° 弧、引き戸は枠平行戸板＋スライド矢印）。
5. **窓（4 種の描き分け）**: 掃き出し窓（段違い二重サッシ＋屋外ガイド線）、腰高窓（平行二重細線）、高窓（破線サッシ＋`H`）、FIX 窓（中央単一太線）。
6. **選択・エラーハイライト**: 選択時青・診断ハイライト時赤で開口枠を強調。

### 2.3 主要住宅設備シンボル & 家具スケール視覚ガイドの 2D 描画（Layer 3.5・Slice B-3）
- **住宅設備（`showFixtures` 既定 ON）**:
  - **システムキッチン（5 形状）**: I型・ペニンシュラ・アイランド（シンク＋3口コンロ、対面カウンター強調、任意背面カップボード）、L型（6頂点ポリゴン、`l_turn_side` 反映）、II型（2列平行＋通路幅 `aisle_width_mm`）。
  - **トイレ（タンクあり vs タンクレス）**: タンクあり（背面独立タンク矩形＋便座楕円、`400×760mm`）vs タンクレス（一体型スリム楕円、`380×670mm`）＋任意側面手洗いカウンター。
  - **洗面化粧台 & 洗濯機**: 化粧台矩形（`600`〜`1200mm` 等実寸）＋洗濯機防水パン（`640×640` / `740×640`、ドラム式は前面ドア弧線＋`W`）。
  - **浴室（浴槽）**: `1616` / `1620` 等に応じた二重矩形浴槽＋洗い場領域。
- **家具スケール視覚ガイド（`showFurnitureGuides` 既定 ON、スコア非連動の控えめ点線）**:
  - LDK（4人掛けダイニング＋3人掛けソファ＋ローテーブル）、主寝室（ダブルベッド）、子ども室（シングルベッド＋学習机）を薄い破線矩形＋簡易記号で描画。

### 2.4 下階透かし表示（オニオンスキン）＆ 外周寸法線（Slice B-1）
- **下階透かし表示（`showUnderlay` トグル、2F 以上表示時に有効）**: 1 つ下の階の外壁・耐力壁・階段・水回り部屋を `opacity: 0.28` の薄いグレー破線＋水回り薄塗りで Layer 2.5 へ重ね描画。
- **外周寸法線（`showDimensions` トグル、既定 ON）**: 建物外周 4 辺の外側へ寸法線＋テキスト（例：`9,100mm (5.0間)`、`Meter1000` 時は `9,000mm`）を自動描画。

---

## 3. 手動編集 UX & 既存 UI 統合

### 3.1 階段編集 & 到達階 `Void` ロック時の安全拒否（Slice B-1）
- 左サイドバー「パーツ」タブ：実務 9 プリセット＋上がり口方位・回り方向セレクタ。
- プロパティパネル：上がり口/降り口/回り方向/コーナー種別、`90°回転`、`昇降反転`、`階高から段数・蹴上を自動計算`。
- **階段ドラッグ移動・リサイズとロック保護（`AGENTS.md` §4 厳守）**:
  - 移動・リサイズ時に座標一致する到達階 `Void` 部屋を同一 `PatchBatch` で連動更新する。
  - **到達階の対応 `Void` 部屋（または到達階自体）がロックされている場合**: ロック要素の改変および整合破壊を防ぐため、**階段の移動・リサイズ操作自体を拒否** し、ステータスバーへ「到達階の階段吹抜がロックされているため移動できません（先に吹抜のロックを解除してください）」と明示通知する。

### 3.2 住宅設備の定番プリセット選択 UI（Slice B-3）
- 設備クリックまたは部屋選択時の「この部屋の設備」から、定番プリセット（キッチン 5 形状・洗面台・洗濯機パン・トイレ タンクあり/タンクレス・浴室 `1616`/`1620`）＋数値カスタム編集・回転・移動を実行可能にする。自動配置プレビュー（`is_auto_placed == true`）を変更した瞬間に `PatchOp::AddFixture` で永続化。

### 3.3 既存 UI 統合（`TopToolbar`, `StatusBar`, `DesignBriefPanel`, `AiDiffPreviewCard`, `AiChatPanel`, `DiagnosticsPanel`）
- **`TopToolbar.tsx`**:
  - **階切替のセグメントボタン化（Slice A）**: `<select id="floor-selector">` を廃止し、`[1F] [2F] [+]` セグメントボタングループ（1 クリック切替、5 階以上横スクロール、入力フォーカス外での `Alt+1`/`Alt+2`・`PageUp`/`PageDown` キーボード切替）へ置換。
  - 表示トグル群：`寸法線`（既定 ON）・`下階透かし`（既定 OFF、Slice B-1）、`動線表示`（既定 OFF、Slice B-2）、`設備表示`・`家具目安`（既定 ON、Slice B-3）。
- **`StatusBar.tsx`（Slice B-1）**: `EstimateViewModel.site_ratios` から **階別坪数** および **建ぺい率・容積率**（上限超過時は赤強調）を常時 1 行表示。
- **`AiDiffPreviewCard.tsx` & `FloorplanCanvas.tsx`（Slice A）**: `DiffSummaryDto` 表示、キャンバス `変更前 / 変更後` 切替トグル、却下時ワンクリック理由チップ。
- **`AiChatPanel.tsx`（Slice A）**: 選択中要素バッジ（`選択中: 1F LDK (15.0畳)`、解除可）とコンテキスト自動添付。
- **`DesignBriefPanel.tsx`（Slice B-2）**: 既存「設計方針」タブ内に動線方針チェックボックス（浴室洗面分離許容・トイレ厳格化）と生活動線シナリオ一覧を統合。
- **`DiagnosticsPanel.tsx`（Slice B-2）**: Rust 定義の施主向け平易説明（「なぜ問題か」）＋ **`AI に修正依頼`** ワンクリックボタン＋生活動線シナリオ達成一覧。

---

## 4. テスト・検証計画

### 4.1 Rust Core テスト（ユニット・結合・決定論 Evals）
- `T-ST-01`（Slice B-1・`hap-model` / `hap-storage`）: v1・v2 `.hap-savefile` → `SCHEMA_VERSION=3` 透過マイグレーション、`schema_version=4` は `UnsupportedSchemaVersion`。
- `T-ST-02`（Slice B-1・`hap-geometry`）: 階段 5 種コーナー幾何算出（`step_count`＝蹴上数定義、1 坪 U 字 6 段回りのオフセット放射中心で `min_winder_tread_at_300mm >= 150mm` 安定通過・狭小変形時 `< 150mm` 検知）、`OpeningSemanticRole` 7 種決定論分類。
- `T-ST-03`（Slice B-1・`hap-estimator` / `hap-validator`）: 独立 1F 階段の算入・部屋内包階段（`sample_two_story_house()`）二重計上防止、バルコニーの建築面積 1m 控除・延床面積 2m 控除・インナーバルコニー 100% 算入、`SiteRatioSummaryDto` と `SITE-003/004` の完全一致。既存 `phase3_tests` / `phase6_tests` / `phase20` / `phase21` 完全無破壊。
- `T-ST-04`（Slice B-1 / B-2・`hap-validator`）: `STAIR-001〜003`、厳密 `STRUCT-003`、`LAW-001`・`LAW-002`（係数 1.0 簡易免責付き）・`PLAN-006〜009`（`PLAN-009` は最大内接矩形純幾何）、`PLAN-003`（玄関→全室アクセス正本）・`CIRC-001〜004`（浴室洗面分離許容含む）、生活動線定番 6 テンプレート＋エイリアス辞書＋`NotApplicable` 動作。
- `T-ST-05`（Slice A / B-2 / C・`hap-engine` / `hap-ai`）: `PendingProposal` Serde 互換・連続レビュー時 `source_blueprint` 更新・初回ベースライン比 `-3` 点以内ドリフト防止、否定語入り `must_haves` の `verified_by_rust: false` 倒し、コンパイラ自動補正（2F 非バルコニー掃き出し窓化禁止・耐力壁非破壊）、`hap-ai` 内 PNG 生成（ASCII ラベル＋日本語凡例）、決定論 Evals 追加。
- `T-ST-06`（Slice B-3・`hap-model` / `hap-geometry` / `hap-engine`）: `Fixture` の `origin`（背面左端）・`l_turn_side`・`aisle_width_mm` による一意ポリゴン復元、ロック保護、家具視覚ガイドのスコア非連動確認。

### 4.2 Frontend テスト（Vitest：`phase22_stairs_and_floorplan.test.tsx`）
- Slice A: `TopToolbar` 階切替セグメントボタン（1 クリック切替・キーボード切替）、`DiffSummaryDto` 表示＋前後切替、選択中要素バッジ、却下理由チップ。
- Slice B-1: 1F/2F/3階重畳階段描画、到達階 `Void` ロック時の移動拒否通知、玄関ドア・4 種窓の描き分け、`下階透かし`・`寸法線`・`StatusBar` 法規比率表示。
- Slice B-2 / B-3: `DesignBriefPanel` 動線方針、`DiagnosticsPanel` 平易説明＆「AI に修正依頼」、設備 5 形状・タンクあり/なしトイレ描画とプリセット変更、家具視覚ガイド表示トグル。
