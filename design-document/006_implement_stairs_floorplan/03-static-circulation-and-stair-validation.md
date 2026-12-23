# 03. 階段法規・全館静的動線・生活動線動的提案・建築法規/バランスルール & 既存Reviewer連携設計

本書は、**Slice A**（手動レビュー Blueprint 化・リッチ ASCII・`must_haves` 充足表・選択連携・却下チップ）、**Slice B-1**（`STAIR-*` / 厳密 `STRUCT-003`）、**Slice B-2**（全館静的動線・法規/バランス 6 ルール・Stage 1 矛盾解消・コンパイラ自動補正・骨格 Few-shot）、および **Slice C**（VLM 画像レビュー・条件付き Best-of-N）の詳細仕様を定める。

---

## 1. 階段整合・建築法規検証強化（`STAIR-*` / `STRUCT-003`・Slice B-1）

`ValidationProfile::CoreGeometryOnly`（既存テスト互換）では従来の `STRUCT-003` のみを維持し、拡張プロファイル（`BlueprintFull` / `IncrementalPatch` / `HumanDraft`）で以下を有効化する。

| ルール ID | 名称 | 決定論的判定ロジック | Severity |
| :--- | :--- | :--- | :---: |
| **`STAIR-001`** | 複数階の階段接続必須 | `building.floors.len() >= 2` の場合、隣接するすべての階ペア `(floors[i], floors[i+1])` が 1 本以上の有効な `Stair` で連結されていること。 | **`Error`** |
| **`STAIR-002`** | 階段種別×向き×コーナー整合 | `Straight`: `exit == entry.opposite()` かつ長辺 >= 短辺、`corner_style ∈ {FlatLanding, MidLanding}`。<br>`LShaped`: `entry.is_perpendicular(exit)`、`corner_style ∈ {FlatLanding, Winder2Per90, Winder3Per90}`。<br>`UShaped`: `exit == entry`、幅方向 >= `2 × 750mm`、`corner_style ∈ {FlatLanding, SplitLanding2, Winder2Per90, Winder3Per90}`。 | **`Error`** |
| **`STAIR-003`** | 建築基準法施行令第23条相当寸法＆物理整合 | ① 有効幅 `>= 750mm`（`Error`）<br>② 蹴上 `<= 230mm`（`Error`、推奨 `<= 215mm` は `Warning`）<br>③ 踏面 `>= 150mm`（`Error`、推奨 `>= 200mm` は `Warning`）<br>④ **回り段 300mm 位置実測踏面**: [02 §2.2](./02-stair-model-and-geometry-engine.md) 定義の `min_winder_tread_at_300mm >= 150mm`（`Error`、`150〜170mm` は安全注意 `Warning`）<br>⑤ 階高整合（`step_count`＝蹴上げ段数）: `|step_count * riser_height - from_floor.floor_height| <= 30mm`（`Error`）<br>⑥ 直線水平長整合: `straight_tread_count > 0` のとき `straight_run_mm / straight_tread_count >= 150mm`（`Error`） | 法定違反 **`Error`**<br>快適推奨 **`Warning`** |
| **`STRUCT-003`**<br>（厳密化） | 指定乗降口のクリアランス | `compute_stair_geometry(stair)` の **`entry_opening_edge`（下階）**・**`exit_opening_edge`（上階）** そのものに対し、壁非閉塞の連続開放幅 `>= 750mm` かつ外側 100mm が通行可能ハブ（`Hallway | Living | Entrance | Other`）内にあること（横腹開放の抜け穴を封鎖）。 | **`Error`** |

---

## 2. 建築法規・バランス追加 6 ルール（`LAW-001`, `LAW-002`, `PLAN-006`〜`PLAN-009`・Slice B-2）

| ルール ID | 名称 | 決定論的判定ロジック | Severity / スコア反映 |
| :--- | :--- | :--- | :---: |
| **`LAW-001`** | **バルコニー 1m/2m 面積算入＆過大抑制**（建築基準法） | [02 §4.2](./02-stair-model-and-geometry-engine.md) に従い、開放バルコニーの出幅 `> 1000mm`（建築面積 1m 控除後算入）・`> 2000mm`（延床面積 2m 控除後算入）、および三方囲いインナーバルコニー（全面積算入）を自動計算のうえ警告発行。またバルコニー合計面積が **4.5 畳超 または 所属階非吹抜室内面積の 25% 超** の場合は過大バルコニーとして `StructureCost` 軸を減点。 | **`Warning`** ＋ 面積自動算入 ＋ スコア減点 |
| **`LAW-002`** | **居室採光面積の簡易目安**（建築基準法第28条） | `Living` / `Bedroom` の外壁窓（`Window` / `FixedWindow`）合計面積 `Σ(width × height)` が居室床面積の **`1/7`** を下回る場合に検出（開放可能窓 `1/20` 換気注記も併記）。<br>※ **前提・免責明記**: 採光補正係数 = `1.0` と仮定した簡易目安であり、隣地離隔・用途地域・2023年改正緩和を含む正式採光計算は住宅会社にて実施する旨を診断文言に明記する。 | **`Warning`** ＋ `PassiveSite` 軸減点 |
| **`PLAN-006`** | **子ども部屋など同種複数個室の面積公平性** | 主寝室を除く複数 `Bedroom`（または名称に `子ども` / `洋室` を含む同種個室 2 室以上）で、最大室と最小室の面積差が **`1.5 畳（約 2.48m²）超 かつ 20% 超`** の場合に検出。 | **`Warning`** ＋ `SpatialComfort` 軸減点 |
| **`PLAN-007`** | **目標延床坪数レンジとの大幅乖離** | Stage 1（`budget.rs`）時点で「目標坪数 vs 希望所要室合計」の矛盾を事前検出し、調整済み目標セル数またはトレードオフ確認へ回す（Stage 3 で無理に Error 差し戻ししてリトライ枯渇を起こさない）。実測延床坪数が目標から **`±15%`（または `±3.0 坪`）超** 乖離している場合は `Warning`＋スコア減点＋Reviewer 通知とする。 | **`Warning`** ＋ `StructureCost` 軸減点 ＋ Reviewer 通知 |
| **`PLAN-008`** | **2F 水回り直下（LDK / 寝室上）の排水音・配管リスク** | 2F 以上の `Toilet` / `Bathroom` / `Washroom` ポリゴンが下階（1F）の `Living` または `Bedroom` と `>= 0.25m²` 重なっている場合に検出。 | **`Warning`** ＋ `ZoningAcoustics` / `StructureCost` 軸減点 |
| **`PLAN-009`** | **居室の最大内接矩形クリアランス**（純幾何判定） | ヒューリスティックな家具自動配置とは完全分離し、最大内接軸平行矩形 `(short_mm, long_mm)` で決定論判定する：<br>・`Living`（LDK、面積 `>= 12畳`）：`short >= 2730mm && long >= 3640mm` 未満<br>・`Bedroom`（主寝室 `>= 7.5畳`）：`short >= 2730mm && long >= 2730mm` 未満<br>・その他 `Bedroom`（子ども室等）：`short >= 1820mm && long >= 2730mm` 未満 | **`Warning`** ＋ `SpatialComfort` 軸減点 |

---

## 3. 全館統合静的動線チェッカ（`crates/hap-validator/src/circulation.rs`・Slice B-2）

### 3.1 既存 1F 単独グラフとの一本化
M1.5b の `plan_quality.rs` 内 `build_floor_door_graph` / `compute_circulation_hops` / `evaluate_floor_connectivity` を **`BuildingCirculationGraph`**（建物全体単一グラフ）へ一本化する。

- **頂点 `CirculationNode`**: `Exterior` / `Room(FloorId, RoomId)`（`Balcony` 含む）/ `Stair(StairId)`
- **辺 `CirculationEdge`**（`EdgeKind`, `clear_width_mm`, `portal_point`, `distance_mm`, `exterior_side: Option<CardinalSide>`）:
  - `Exterior <-> Room(1F)`: [04 §1.2](./04-2d-floorplan-ui-and-test-plan.md) の正本分類と完全一致させ、`EntranceDoor` / `ServiceDoor` を `ExteriorDoor`、`SweepWindow` を `ExteriorSweepWindow` として接続。
  - `Room(f, a) <-> Room(f, b)`（共有辺 `>= 500mm`）: `Door(OpeningId)` / `OpenPassage`（`Balcony` 接続時は `SweepWindow` も可）。
  - `Room(from, r) <-> Stair(s)` (`StairEntry`) / `Stair(s) <-> Room(to, r)` (`StairExit`): `entry_opening_edge` / `exit_opening_edge` が幅 `>= 750mm` で開放接続。

### 3.2 通り抜けポリシー（Transit Policy）
- **自由通過ハブ**: `Entrance`, `Hallway`, `Living`, `Other`
- **条件付き中継**: `Kitchen`（`Living`/`Hallway`/`Storage`/`Washroom` へ可、`Bedroom` 唯一経路不可）、`Washroom`（`Bathroom`/`Toilet`/`Storage`/`Kitchen` へ可、階段・居室への唯一主通路不可）
- **終端扱い**: `Bedroom`（自室付属 `Storage`/`Balcony` のみ 1 ホップ直結可）、`Bathroom`, `Toilet`, `Storage`（ウォークスルーパントリー等で両側ドアを持つ場合は生活動線目標評価で通過許容）, `Balcony`

### 3.3 静的動線ルール（`PLAN-003` 正本統一 ＋ 新設 `CIRC-001`〜`CIRC-004`）

既存テスト・UI 診断との混乱を防ぐため、**全館到達性の `Diagnostic.rule_id` は既存互換の `"PLAN-003"` を正本とし、`CIRC-002` の別名は廃止して `CIRC-001`〜`CIRC-004` へ連番整理** する。

| ルール ID | 名称 | 決定論的判定ロジック | Severity | 例外・設定 |
| :--- | :--- | :--- | :---: | :--- |
| **`PLAN-003`**<br>（正本統一） | **玄関からすべての部屋へのアクセス必須** | **`Entrance` 起点**（なし時は外壁ドア接続の 1F `Living` 起点）で通り抜けポリシー付き BFS を実行し、**全階のすべての非吹抜部屋（1F 全室・全階段・2F 全室・`Balcony` 含む）へ到達可能であること**。違反時は境界カット辺を診断へ明記。 | **`Error`** | 必須 |
| **`CIRC-001`** | 玄関の屋外接続必須 | `Entrance` が `Exterior` と `ExteriorDoor` で直接接続していること（`Entrance` なし時は 1F に外壁ドア 1 つ以上）。 | **`Error`** | 必須 |
| **`CIRC-002`** | 浴室↔洗面脱衣室の直接接続（推奨） | 同一階に `Bathroom` と `Washroom` がある場合、`Bathroom` が `Washroom` と直接ドア接続していること（および浴室が LDK・玄関直結でないこと）。 | **`Warning`**（推奨） | **`circulation_preferences.allow_separate_bath_and_washroom == true`** 時は **警告も抑止して許容**。 |
| **`CIRC-003`** | 個室・水回りの扉必須 | `Bathroom`, `Toilet`, `Bedroom` が他室と `OpenPassage`（壁なし完全開放）で接していないこと（`Bedroom` ↔ 付属 `Storage` オープン収納のみ `Warning`）。 | **`Error`** | 必須 |
| **`CIRC-004`** | トイレの直結・経由品質 | `Toilet` の `Living`/`Kitchen` 直結、または `Bedroom` 経由のみの到達を検出。 | **`Warning`** | `circulation_preferences.strict_toilet_isolation == true` で `Error` 昇格 |

---

## 4. 生活動線テンプレート検証・手動レビュー Blueprint 化・自動補正・Reviewer 強化

### 4.1 定番テンプレート＋正規化エイリアスによる生活動線検証（Slice B-2）

自由記述による表記揺れ・評価ブレを防ぐため、**Rust Core に定番 6 テンプレート＋正規化エイリアス辞書** を持ち、AI はヒアリングした生活スタイルに応じて該当テンプレートの選択・カスタマイズ提案を行う。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationTemplateId {
    /// 帰宅ただいま手洗い（玄関 -> 洗面所）
    ReturnHandwash,
    /// トイレ手洗い（トイレ -> 洗面所）
    ToiletToWashroom,
    /// 買物搬入（玄関 または 接道側勝手口/掃き出し窓 -> パントリー/キッチン）
    GroceryToPantry,
    /// 洗濯完結（洗面脱衣/ランドリー -> バルコニー/室内干し/ファミクロ）
    LaundryFlow,
    /// 来客分離（玄関 -> LDK・トイレがプライベート寝室・脱衣室を経由しない）
    GuestSeparation,
    /// 老後 1F 完結（1F 主寝室 -> トイレ・浴室・LDK が 1F 内で近接完結）
    OneFloorAging,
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
    pub template_id: CirculationTemplateId,
    pub name: String,
    /// テンプレート既定値を基準とする許容経由部屋数上限。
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
    /// ユーザーから明確な「浴室と洗面の分離」指示がある場合に true（CIRC-002 を許容）。
    #[serde(default)]
    pub allow_separate_bath_and_washroom: bool,
    /// トイレの LDK 直結・寝室経由を Error 扱いとする厳格モード（CIRC-004）。
    #[serde(default)]
    pub strict_toilet_isolation: bool,
    /// AI が生活スタイルから提案し、承認された生活動線シナリオ群。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifestyle_goals: Vec<LifestyleCirculationGoal>,
}
```

- **正規化エイリアス辞書（Rust 側）**: `pantry` = `["パントリー", "食品庫", "食料庫"]`、`scl` = `["SCL", "シューズクローク", "土間収納", "玄関収納"]`、`washroom` = `RoomKind::Washroom` または `["洗面", "脱衣", "ランドリー"]` 等を正規化解決する。
- **駐車場側アプローチの近似前提**: 現行 `Site` モデルには駐車場位置がなく接道辺（`site.road_edges`）のみのため、「車付近の勝手口/掃き出し窓」は **接道方位（`approach_sides`）の外壁開口** として解決する前提を明記する。
- **アンカー未該当時の扱い**: 対象部屋（例：パントリー）が図面に存在しない場合は **`NotApplicable`（スコア非減点）** とし、部屋自体の有無チェックは **`must_haves` 充足表側と明確に責務分離** する。
- **過度な厳格化ガード**: `max_intermediate_rooms` はテンプレート既定値（例：帰宅手洗い `1`、買物搬入 `1`、トイレ→洗面 `1`）を基準とし、AI が勝手に極端な値を設定してスコアを不安定化させない。

### 4.2 手動レビューの `Stage3Blueprint` 再コンパイル化 ＆ 前回 Blueprint 保持（Slice A / B-2）

- **データ保持（Serde 互換＆連続レビュー更新）**:
  - **承認前（`PendingProposal`、`crates/hap-ai/src/lib.rs`）**: `#[serde(deny_unknown_fields)]` 互換を維持するため、以下フィールドをすべて `#[serde(default, skip_serializing_if = "Option::is_none")]` 付きで追加する：
    - `designer_profile_id: Option<String>`（提案作成元モデル ID）
    - `baseline_score_total: Option<u8>`（初回合格案のベースラインスコア）
    - `source_blueprint: Option<CompileFloorplanBlueprintArgs>`
    - `source_budget: Option<AreaBudgetReport>`
    - `source_zoning: Option<ZoningPlan>`
  - **連続レビュー時の更新**: 2 回目以降のレビューで修正案が採用された場合、**`source_blueprint` を更新後の Blueprint へ必ず差し替える**（`baseline_score_total` は初回合格案の値を維持する）。
  - **承認後（`hap-model::StoredBlueprintSnapshot`）**: `ProjectDocument.last_compiled_blueprint: Option<StoredBlueprintSnapshot>`（`applied_revision: u64`, `blueprint_json: serde_json::Value`）として永続化。
- **手動レビューの Blueprint 再コンパイル化（Slice A 最優先）**:
  1. `run_detached_review_job` で `pending.source_blueprint` が存在し対象階にロックがない場合、設計 AI への修正依頼は `IncrementalPatchOnly` ではなく **`AiToolMode::Stage3Blueprint`** で直前 Blueprint の部分修正・再コンパイルを実行する（ロック階・手動編集済み図面のみ `IncrementalPatchOnly` へフォールバック）。
  2. 自動・手動レビュー後の修正でも **最大 1 回のコンパイルエラー自己修正リトライ** を許可する。
  3. **累積劣化ドリフト防止付き採否判定**: `BlueprintFull` ハードエラー 0 件かつ `Critical`/`Major` 指摘に対する修正であれば、直前比ではなく **「初回ベースライン（`baseline_score_total`）比で累計 `-3` 点以内（`rev_score.total + 3 >= baseline_score_total`）」** に限り採用を許容し、前後スコア差分と「修正前案へ戻す」復帰手段（または直前案比較）を提示する。
- **チャットからの 8 割維持・部分ブラッシュアップ（Slice B-2）**:
  - 承認後の修正指示時、`doc.revision == snapshot.applied_revision` かつ対象階にロックがない場合、Stage 3 へ `previous_blueprint_json` を注入する。手動編集済み・ロック時は `floor_only` / `IncrementalPatch` へフォールバック。

### 4.3 Stage 1 矛盾解消・Rust コンパイラ自動補正・条件別骨格 Few-shot（Slice B-2）
1. **Stage 1（`budget.rs`）での目標坪数×所要室矛盾の事前検出**: 目標坪数と所要室合計セル数が 15% 超乖離していれば `over_budget_warning` と調整済みセル配分を事前提示し、Stage 3 リトライ枯渇を防ぐ。
2. **Blueprint コンパイラ（`blueprint_compiler.rs`）の安全自動補正**:
   - **階段寸法自動算出**: `BlueprintStair` の `turn_direction`, `corner_style` を保存し、`recommended_stair_dimensions` と半幅開放壁（U字対応）を自動生成。
   - **玄関外壁ドアの自動補完**: `Entrance` に接道側外壁ドア指定が漏れている場合のみ自動補完（`CIRC-001` 回避）。
   - **採光 1/7（`LAW-002`）窓サイズ自動調整（安全制限付き）**:
     - **`sill_height = 0` の掃き出し窓化は「1F 外壁、または 2F 以上で隣接 `Balcony` と接する外壁辺」のみに厳格制限** する（転落危険を完全防止）。
     - 2F 以上の一般外壁では **腰高窓（`sill_height >= 800〜900mm`）の幅拡張のみ** に限定し、かつ **耐力壁（`is_load_bearing == true`）の必要壁長や隅角部クリアランスを破壊しない範囲** のみ補正する。
   - 既存の `OPEN-004` 自動回避と統合し、LLM を空間構成へ集中させる。
3. **条件別の骨格 Few-shot 動的注入（代表 5 パターン）**: Stage 1 算出の「接道方位 × 階数 × 規模」に応じ、代表 5 パターン（南2F・北2F・東西2F・部分2F・平屋）のうち該当 1 パターンのみ動的注入する。

### 4.4 既存 `reviewer.rs` 強化（Slice A / B-2 / C）
1. **短期即効（Slice A）：リッチ ASCII 図＆各室実寸・アスペクト比＆`must_haves` 充足表**:
   - `render_doc_floor_ascii` にドア（`D`）・窓（`W`）・階段乗降口（`UP`/`DN`）・接道方位ラベルを埋め込む。
   - 各室サマリに **幅×奥行（mm）・アスペクト比・最大内接矩形寸法** を明記する。
   - **`DesignBrief` 上限の定数分離**: `crates/hap-model/src/document.rs` の共用定数 `MAX_DESIGN_BRIEF_ITEMS = 12` を **`MAX_DESIGN_BRIEF_MUST_HAVES = 20`** と **`MAX_DESIGN_BRIEF_AVOIDS = 12`** へ分離し、コンテキスト投入時の総文字数目安上限を **1,200 文字（約 400〜500 トークン）** とする（`in-app-ai-architecture.md` §4 の 150〜300 トークン記載は人間承認のうえ整合更新する）。
   - **`must_haves` 充足表の誤爆防止**: `verified_by_rust: true` は **否定語（`不要` / `なし` / `無し` / `避け` / `いらない` / `置かない`）を含まない明確な正規化肯定パターン・数値目標・生活動線テンプレートのみ** に限定し、曖昧・否定含有文は必ず `verified_by_rust: false`（レビュー AI 判定）へ倒す。レビュー AI は必須要望の未充足を `ReviewIssueSeverity::Critical` として扱う。
2. **選択中要素コンテキスト注入 & 却下理由チップ（Slice A）**: 選択中要素の ID・名称・階・寸法を自動添付、却下時の理由チップを次ターンへ引き継ぎ。
3. **中核連携 & 診断平易化（Slice B-2）**: 新設メトリクス（階段・設備・`LAW-001,002`・`PLAN-006〜009`・生活動線達成一覧）をレポートへ追記。各ルール ID に施主向け平易説明（「なぜ問題か」）を Rust 側で定義。
4. **視覚レビュー（Slice C）：`hap-ai` 内（`hap-geometry` 非依存）の簡易 PNG レンダラ**:
   - **`hap-geometry` へ重い画像/フォント依存を入れない**: PNG レンダラは **`hap-ai` 内（または専用クレート `hap-render-preview`）** へ配置し、`core-architecture.md` §3 のクレート責務を守る。
   - **フォント非依存・CI 完全決定論**: 日本語フォント未導入環境・バイナリ肥大化を避けるため、生成 PNG 内の部屋ラベルは **ASCII 短縮記号＋番号（`LD`, `BR1`, `ST`, `WC` 等）のみ** を内蔵ビットマップ／ベクタグリフで描画し、日本語の部屋名・畳数凡例はテキスト側レポートで 1:1 対応付ける。
   - `LlmRequest.image_attachments` 経由で画像対応プロバイダ（Gemini / Anthropic / OpenAI）へ添付し、非対応プロバイダはテキスト＋リッチ ASCII へ自動フォールバック。
5. **Best-of-N（Slice C・Evals ゲート付き条件採用）**: 既定 OFF（1 案生成）。Slice B-2 実測 Evals で初手局所解の課題が確認された場合のみ、任意 ON の「じっくり 2 案比較生成」モードを追加。
6. **非退行判定（`hap-engine`）**: `FloorPlanMetrics` に `stair_spec_violations` / `missing_floor_stair_links` / `circulation_rule_violations` を追加し、`IncrementalPatch` で退行のみ厳格拒否する。
