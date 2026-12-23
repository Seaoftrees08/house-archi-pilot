# 03. 階段法規・全館静的動線・生活動線動的提案・建築法規4ルール & 既存Reviewer連携設計

本書は、Phase 2（`hap-validator`, `hap-engine`）および Phase 3（`hap-ai`）の詳細仕様を定める。
Milestone 1.5b 実装済みの `DesignBrief`・`PlanQualityScore`・`CirculationHopsSummary`・`reviewer.rs` との重複を排除し、単一グラフ基盤へ統合する。

---

## 1. 階段整合・建築法規検証強化（`STAIR-*` / `STRUCT-003`）

`ValidationProfile::CoreGeometryOnly`（既存テスト互換）では従来の `STRUCT-003` のみを維持し、拡張プロファイル（`BlueprintFull` / `IncrementalPatch` / `HumanDraft`）で以下を有効化する。

| ルール ID | 名称 | 決定論的判定ロジック | Severity |
| :--- | :--- | :--- | :---: |
| **`STAIR-001`** | 複数階の階段接続必須 | `building.floors.len() >= 2` の場合、隣接するすべての階ペア `(floors[i], floors[i+1])` が 1 本以上の有効な `Stair` で連結されていること。 | **`Error`** |
| **`STAIR-002`** | 階段種別×向き×コーナー整合 | `Straight`: `exit == entry.opposite()` かつ長辺 >= 短辺、`corner_style ∈ {FlatLanding, MidLanding}`。<br>`LShaped`: `entry.is_perpendicular(exit)`、`corner_style ∈ {FlatLanding, Winder2Per90, Winder3Per90}`。<br>`UShaped`: `exit == entry`、幅方向 >= `2 × 750mm`、`corner_style ∈ {FlatLanding, SplitLanding2, Winder2Per90, Winder3Per90}`。 | **`Error`** |
| **`STAIR-003`** | 建築基準法施行令第23条相当寸法＆物理整合 | ① 有効幅 `>= 750mm`（`Error`）<br>② 蹴上 `<= 230mm`（`Error`、推奨 `<= 215mm` は `Warning`）<br>③ 踏面 `>= 150mm`（`Error`、推奨 `>= 200mm` は `Warning`）<br>④ **回り段 300mm 位置実測踏面**: `min_winder_tread_at_300mm >= 150mm`（`Error`、`150〜170mm` は安全注意 `Warning`）<br>⑤ 階高整合: `|step_count * riser_height - from_floor.floor_height| <= 30mm`（`Error`）<br>⑥ 水平進行長整合: `horizontal_run_mm` に対し実測踏面 `>= 150mm`（`Error`） | 法定違反 **`Error`**<br>快適推奨 **`Warning`** |
| **`STRUCT-003`**<br>（厳密化） | 指定乗降口のクリアランス | `compute_stair_geometry(stair)` の **`entry_opening_edge`（下階）**・**`exit_opening_edge`（上階）** そのものに対し、壁非閉塞の連続開放幅 `>= 750mm` かつ外側 100mm が通行可能ハブ（`Hallway | Living | Entrance | Other`）内にあること（横腹開放の抜け穴を封鎖）。 | **`Error`** |

---

## 2. 建築法規・バランス追加ルール（`LAW-001`, `LAW-002`, `PLAN-006`〜`PLAN-009`）

M1.5 完了後の実画面検証で判明した法規・面積バランス・騒音/配管・家具配置の抜け穴を、拡張プロファイルで決定論的に検知する。

| ルール ID | 名称 | 決定論的判定ロジック | Severity / スコア反映 |
| :--- | :--- | :--- | :---: |
| **`LAW-001`** | **バルコニー奥行 2m・床面積算入ルール**（建築基準法・昭和61年通達） | `RoomKind::Balcony` の室内側外壁からの最大出幅（奥行）を算出：<br>① 出幅 **`> 2000mm`（2m 超）**: 建築基準法の床面積不算入特例から外れるため、先端 2m 控除後の超過面積を延床面積へ自動算入し、法規警告を発行。<br>② バルコニー合計面積が **4.5 畳超 または 所属階非吹抜室内面積の 25% 超**: 過大バルコニーとして `StructureCost` 軸を減点。 | **`Warning`** ＋ 延床自動算入 ＋ スコア減点 |
| **`LAW-002`** | **居室採光面積目安**（建築基準法第28条） | `Living` / `Bedroom` の外壁窓（`Window` / `FixedWindow`）の合計開口面積 `Σ(width × height)` が、当該居室床面積の **`1/7`** を下回る場合（簡易採光基準目安）に検出。併せて開放可能窓（`Window`）面積が床面積の `1/20` 未満の場合は換気注記を付与。 | **`Warning`** ＋ `PassiveSite` 軸減点 |
| **`PLAN-006`** | **子ども部屋など同種複数個室の面積公平性** | 同一プロジェクト内で主寝室を除く複数 `Bedroom`（または名称に `子ども` / `洋室` を含む同種個室 2 室以上）について、最大室と最小室の面積差が **`1.5 畳（約 2.48m²）超 かつ 20% 超`** の場合に検出。 | **`Warning`** ＋ `SpatialComfort` 軸減点 |
| **`PLAN-007`** | **目標延床坪数レンジとの大幅乖離** | Stage 1（`AreaBudgetReport`）の目標延床坪数が与えられている場合、生成ドキュメントの実測延床坪数が目標から **`±15%`（または `±3.0 坪`）超** 乖離している場合に検出（30〜33 坪希望に対する 38 坪超過を防止）。 | Stage 3 Blueprint 検証では **`Error`**（差し戻し）、通常検証では **`Warning`** |
| **`PLAN-008`** | **2F 水回り直下（LDK / 寝室上）の排水音・配管リスク** | 2F 以上の `Toilet` / `Bathroom` / `Washroom` ポリゴンが、下階（1F）の `Living` または `Bedroom` ポリゴンと正の面積（`>= 0.25m²`）で重なっている場合に検出（排水音懸念および給排水配管の縦系統分散を抑制）。 | **`Warning`** ＋ `ZoningAcoustics` / `StructureCost` 軸減点 |
| **`PLAN-009`** | **居室の標準家具配置クリアランス不足** | `hap-geometry::furniture` 算出の主要家具目安ガイド（LDK: ダイニング＋ソファ、主寝室: ダブルベッド、子ども室: シングルベッド＋机）がドア開閉軌跡非干渉＋最低通路幅 `600mm` を保って収まらない（`fits_comfortably == false`）場合に検出。 | **`Warning`** ＋ `SpatialComfort` 軸減点 |

---

## 3. 全館統合静的動線チェッカ（`crates/hap-validator/src/circulation.rs`）

### 3.1 既存 1F 単独グラフとの一本化
M1.5b で追加された `plan_quality.rs` 内の `build_floor_door_graph` / `compute_circulation_hops` および `evaluate_floor_connectivity` を **`BuildingCirculationGraph`**（建物全体単一グラフ）へ一本化し、二重管理を廃止する。

- **頂点 `CirculationNode`**: `Exterior` / `Room(FloorId, RoomId)`（`Balcony` 含む）/ `Stair(StairId)`
- **辺 `CirculationEdge`**（`EdgeKind`, `clear_width_mm`, `portal_point`, `distance_mm`, `exterior_side: Option<CardinalSide>`）:
  - `Exterior <-> Room(1F)`: `ExteriorDoor(OpeningId)`（玄関・勝手口、`width >= 700mm`）、`ExteriorSweepWindow(OpeningId)`（掃き出し窓 `sill <= 100mm && height >= 1800mm`：生活動線シナリオの車側代替出入口およびバルコニー出入口として認識）。
  - `Room(f, a) <-> Room(f, b)`（共有辺 `>= 500mm`）: `Door(OpeningId)` / `OpenPassage`。
  - `Room(from, r) <-> Stair(s)` (`StairEntry`) / `Stair(s) <-> Room(to, r)` (`StairExit`): `entry_opening_edge` / `exit_opening_edge` が幅 `>= 750mm` で開放接続。

### 3.2 通り抜けポリシー（Transit Policy）
- **自由通過ハブ**: `Entrance`, `Hallway`, `Living`, `Other`
- **条件付き中継**: `Kitchen`（`Living`/`Hallway`/`Storage`/`Washroom` へ可、`Bedroom` 唯一経路不可）、`Washroom`（`Bathroom`/`Toilet`/`Storage`/`Kitchen` へ可、階段・居室への唯一主通路不可）
- **終端扱い**: `Bedroom`（自室付属 `Storage`/`Balcony` のみ 1 ホップ直結可）、`Bathroom`, `Toilet`, `Storage`（ウォークスルーパントリー等で両側ドアを持つ場合は生活動線目標評価で通過許容）, `Balcony`

### 3.3 静的動線ルール（`CIRC-001` 〜 `CIRC-005` / 刷新 `PLAN-003`）

| ルール ID | 名称 | 決定論的判定ロジック | Severity | 例外・設定 |
| :--- | :--- | :--- | :---: | :--- |
| **`CIRC-001`** | 玄関の屋外接続必須 | `Entrance` が `Exterior` と `ExteriorDoor` で直接接続していること（`Entrance` なし時は 1F に外壁ドア 1 つ以上）。 | **`Error`** | 必須 |
| **`CIRC-002`**<br>（`PLAN-003` 統合） | **玄関からすべての部屋へのアクセス必須** | **`Entrance` 起点**（なし時は外壁ドア接続の 1F `Living` 起点）で通り抜けポリシー付き BFS を実行し、**全階のすべての非吹抜部屋（1F 全室・全階段・2F 全室・`Balcony` 含む）へ到達可能であること**。違反時は境界カット辺（例：`玄関 -> LDK -> [壁遮断: 階段(entry:west)] -> 2F全域`）を診断へ明記。 | **`Error`** | 必須（互換のため `rule_id = "PLAN-003"` 発行） |
| **`CIRC-003`** | 浴室↔洗面脱衣室の直接接続（推奨） | 同一階に `Bathroom` と `Washroom` がある場合、`Bathroom` が `Washroom` と直接ドア接続していること（および浴室が LDK・玄関直結でないこと）。 | **`Warning`**（推奨） | **`circulation_preferences.allow_separate_bath_and_washroom == true`**（明確な分離指示）時は **警告も抑止して許容**。 |
| **`CIRC-004`** | 個室・水回りの扉必須 | `Bathroom`, `Toilet`, `Bedroom` が他室と `OpenPassage`（壁なし完全開放）で接していないこと（`Bedroom` ↔ 付属 `Storage` オープン収納のみ `Warning`）。 | **`Error`** | 必須 |
| **`CIRC-005`** | トイレの直結・経由品質 | `Toilet` の `Living`/`Kitchen` 直結、または `Bedroom` 経由のみの到達を検出。 | **`Warning`** | `circulation_preferences.strict_toilet_isolation == true` で `Error` 昇格 |

---

## 4. AI 生活動線の動的提案＆静的検証 ＋ 既存 Reviewer AI 連携（Phase 3）

### 4.1 動的動線目標モデル（`hap-model::CirculationPreferences`）

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationAnchor {
    RoomKind { room_kind: RoomKind },
    RoomNameContains { keyword: String },
    /// 接道・駐車側（または指定方位）の外壁ドア（玄関・勝手口）。
    ExteriorDoor {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preferred_side: Option<CardinalSide>,
    },
    /// 接道・駐車側（または指定方位）の人が出入りできる掃き出し窓（車からの荷物搬入等）。
    ExteriorSweepWindow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preferred_side: Option<CardinalSide>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationGoalPriority {
    Must,
    #[default]
    Prefer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifestyleCirculationGoal {
    pub id: String,
    pub name: String,
    pub from_anchors: Vec<CirculationAnchor>,
    pub to_anchors: Vec<CirculationAnchor>,
    pub max_intermediate_rooms: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_distance_mm: Option<i64>,
    #[serde(default)]
    pub priority: CirculationGoalPriority,
    pub rationale: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationPreferences {
    #[serde(default)]
    pub allow_separate_bath_and_washroom: bool,
    #[serde(default)]
    pub strict_toilet_isolation: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifestyle_goals: Vec<LifestyleCirculationGoal>,
}
```

- **静的評価（`evaluate_lifestyle_goals`）**: `BuildingCirculationGraph` 上で各シナリオの最短経路・経由室数・概算距離（mm）・経路名リストを算出し、`CIRC-GOAL` 診断および `PlanQualityScore` の既存 `DesignPrincipleAxis::DailyCirculation` 軸へ反映する。
- **AI 動的ヒアリング・提案**: `architectural_guide.md` と Stage 2（`ZoningPlan`）を拡張し、不動産営業・設計士のように施主の暮らし（車移動・まとめ買い・帰宅手洗い・来客・育児・老後等）から生活動線シナリオ（例：玄関→洗面、トイレ→洗面、玄関または車付近の勝手口/掃き出し窓→パントリー等）を **動的に生成・提案** する。反映は `PatchOp::UpdateCirculationPreferences` として既存の承認フロー（`WaitingForApproval`）を通す。

### 4.2 前回 Blueprint 保持による「8 割維持・部分ブラッシュアップ」
「北側廊下を潰して LDK を広げ、パントリーを横向きにして」のような反復修正で全体が別物に作り直される問題を防ぐため、直前にコンパイル成功した Blueprint 入力を軽量保持する。

- **データ構造（`hap-model::StoredBlueprintSnapshot`、クレート依存 DAG を壊さない JSON 保持）**:
  ```rust
  #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
  #[serde(deny_unknown_fields)]
  pub struct StoredBlueprintSnapshot {
      /// この Blueprint が適用された直後の ProjectDocument.revision。
      pub applied_revision: u64,
      /// Stage 3 `CompileFloorplanBlueprintArgs` の JSON スナップショット。
      pub blueprint_json: serde_json::Value,
  }
  ```
- **安全ガード付き部分反復フロー**:
  1. Blueprint 承認・適用時に `ProjectDocument.last_compiled_blueprint` へ `(applied_revision, blueprint_json)` を保存する。
  2. ユーザーが既存間取りへの修正指示を出した際、`doc.revision == snapshot.applied_revision`（人間による未反映の手動微調整がない）かつ対象階にロック要素がない場合、Stage 3 コンテキストへ **`previous_blueprint_json` を注入** し、「変更指示に関係ない部屋の `rects`・`stairs`・`doors` は極力維持し、該当箇所のみ修正した Blueprint を提出せよ」と指示する。
  3. もし人間の手動編集で `revision` が進んでいる場合やロック要素がある場合は、手動編集やロックを絶対に上書き消失させないため、従来どおり **`floor_only`（未ロック階限定）または `propose_layout_patch`（`IncrementalPatch`）へ自動フォールバック** する。

### 4.3 Blueprint コンパイラ強化 & 既存 `reviewer.rs` 強化（要望チェック＋マルチモーダル画像レビュー）
1. **Blueprint コンパイラ（`crates/hap-ai/src/blueprint_compiler.rs`）**:
   - `BlueprintStair` に `turn_direction`, `corner_style` を追加し、`Stair` モデルへ向き・段数・蹴上・踏面を欠落なく出力。
   - 複数階での階段必須事前検証（`STAIR-001`）、`entry_opening_edge`/`exit_opening_edge` ベースの半幅開放壁生成（U字階段の正確な壁生成）、掃き出し窓の `sill_height = 0` 生成、目標坪数乖離チェック（`PLAN-007`）。
2. **既存レビュー AI レポート拡充（`crates/hap-ai/src/reviewer.rs::build_reviewer_input_report`）**:
   - M1.5b 実装済みのレビュー AI 入力レポートへ以下を追記し、別モデルによる客観指摘精度を引き上げる：
     - 階段一覧（種別・コーナー形式・向き・蹴上/踏面・回り段 300mm 踏面）
     - 主要設備・家具目安の配置状況（キッチン種別/対面成立可否・洗面台幅・洗濯機・トイレ種別・浴室規格・家具クリアランス `PLAN-009`）
     - バルコニー出幅（`LAW-001` 2m 判定）・居室採光 1/7（`LAW-002`）・2F 水回り直下（`PLAN-008`）
     - 子ども部屋面積差（`PLAN-006`）・延床実測坪数 vs 目標坪数（`PLAN-007`）
     - 動的提案された `LifestyleCirculationGoal` の達成・未達一覧と実測経路
3. **レビュー AI の「施主要望チェックリスト照合」**:
   - 直近セッションのユーザー回答および `DesignBrief.must_haves` を箇条書き要件（例：`30〜33坪`, `対面キッチン`, `電気乾燥機＋縦型洗濯機`, `老後1F完結`）としてレビュー AI へ明示供給する。
   - `FloorplanReviewReport` に省略可能フィールド `#[serde(default)] pub requirement_checks: Vec<RequirementCheckItem>`（`requirement`, `status: Satisfied | Partial | Unmet`, `note`）を追加し、取りこぼし要件を確実に `Revise` 指摘へ繋げる。
4. **マルチモーダル平面図画像レビュー（Rust Core 簡易 PNG レンダラ ＋ 画像対応プロバイダ）**:
   - **Core 集約の原則遵守**: フロントエンド依存を避けるため、`hap-geometry` / `hap-ai` 内の純 Rust 軽量 2D ラスタライザ（例：`tiny-skia` または軽量 RGB/PNG エンコーダ）で 1F/2F の簡易平面図 PNG（部屋色分け＋ラベル＋畳数＋壁＋開口＋階段段板/矢印＋主要設備＋家具目安、各階 800×600px 程度）をメモリ内生成する。
   - `LlmRequest` へ `#[serde(default)] pub image_attachments: Vec<ImageAttachment>`（`mime_type: "image/png"`, `base64_data`）を追加し、Gemini / Anthropic / OpenAI の画像入力対応プロバイダではレビュー AI リクエストへ 1F/2F 画像を添付する（画像非対応プロバイダ・CLI・テストモックでは自動的に既存のテキスト＋ASCII のみへ安全フォールバック）。
5. **非退行判定（`hap-engine`）**: `FloorPlanMetrics` に `stair_spec_violations` / `missing_floor_stair_links` / `circulation_rule_violations` を追加し、`IncrementalPatch` で退行のみ厳格拒否する。
