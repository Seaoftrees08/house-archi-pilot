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
| **`PLAN-007`** | **目標延床坪数レンジとの大幅乖離** | Stage 1（`budget.rs`）時点で「目標坪数 vs 希望所要室合計」の矛盾を事前検出し、調整済み目標セル数またはトレードオフ確認へ回す（Stage 3 で無理に Error 差し戻ししてリトライ枯渇を起こさない）。生成ドキュメントの実測延床坪数が目標から **`±15%`（または `±3.0 坪`）超** 乖離している場合は `Warning`＋スコア減点＋Reviewer 通知とする。 | **`Warning`** ＋ `StructureCost` 軸減点 ＋ Reviewer 通知 |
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

### 4.2 前回 Blueprint 保持＆手動レビューの `Stage3Blueprint` 再コンパイル化（Slice A / B）
現行の `reviewer.rs` では、手動レビュー修正が `AiToolMode::IncrementalPatchOnly`（生 mm 座標パッチ）へ落ちており、配置変更指摘の反映失敗が多発する。また自動・手動ともコンパイル失敗時の自己修正リトライが 0 回かつ 1 点でも下がると即破棄（`rev_score.total < best_score.total`）となっている。

- **データ保持（承認前＆承認後）**:
  - **承認前（`PendingProposal`）**: Blueprint 生成由来の提案には `source_blueprint: Option<CompileFloorplanBlueprintArgs>`, `source_budget: Option<AreaBudgetReport>`, `source_zoning: Option<ZoningPlan>` をメモリ保持する。
  - **承認後（`hap-model::StoredBlueprintSnapshot`）**: クレート依存 DAG を壊さない JSON 保持として `ProjectDocument.last_compiled_blueprint: Option<StoredBlueprintSnapshot>`（`applied_revision: u64`, `blueprint_json: serde_json::Value`）を永続化する。
- **手動レビューの Blueprint 再コンパイル化（Slice A 最優先）**:
  1. `run_detached_review_job` で `pending.source_blueprint` が存在し対象階にロックがない場合、設計 AI への修正依頼は `IncrementalPatchOnly` ではなく **`AiToolMode::Stage3Blueprint`** で直前 Blueprint の部分修正・再コンパイルを実行する（ロック階・手動編集済み図面のみ従来どおり `IncrementalPatchOnly` へ安全フォールバック）。
  2. 自動・手動レビュー後の修正でも **最大 1 回のコンパイルエラー自己修正リトライ** を許可する。
  3. **採否判定の改善**: `BlueprintFull` ハードエラー 0 件かつ `Critical`/`Major` 指摘に対する修正であれば、**`rev_score.total + 3 >= best_score.total`（軽微な -3 点以内のスコア変動）を許容** し、前後スコア差分と解消項目を明記して `WaitingForApproval` へ提示する。
- **チャットからの 8 割維持・部分ブラッシュアップ（Slice B）**:
  - 承認後の修正指示時、`doc.revision == snapshot.applied_revision` かつ対象階にロックがない場合、Stage 3 へ `previous_blueprint_json` を注入し、「無関係な部屋の `rects`/`stairs`/`doors` は維持し該当箇所のみ修正せよ」と指示する。手動編集で `revision` が進んでいる場合やロックがある場合は自動で `floor_only` / `IncrementalPatch` へフォールバックする。

### 4.3 Stage 1 矛盾解消・Rust コンパイラ自動補正・条件別骨格 Few-shot（リトライ枯渇防止）
制約追加による Stage 3 リトライ枯渇を防ぎ、**「LLM は空間構成（トポロジー）に集中・数値と法規の辻褄は Rust が吸収」** する分業を徹底する。

1. **Stage 1（`budget.rs`）での目標坪数×所要室矛盾の事前検出**:
   - ユーザー希望の目標坪数と所要室合計セル数が 15% 超乖離している場合、Stage 1 のレポートに `over_budget_warning` と「現実的な各室調整済みセル配分（または面積拡大／室数削減の選択肢）」を明示し、Stage 3 の無意味な失敗ループを防ぐ。
2. **Blueprint コンパイラ（`blueprint_compiler.rs`）の自動補正層**:
   - **階段寸法自動算出**: `BlueprintStair` の `turn_direction`, `corner_style` を保存し、`recommended_stair_dimensions` で階高整合した段数・蹴上・踏面を自動算出。`entry_opening_edge`/`exit_opening_edge` ベースの半幅開放壁（U字階段対応）を生成。
   - **玄関外壁ドアの自動補完**: `Entrance` 部屋が外壁に接しているのに玄関ドア宣言が漏れている場合、接道側外壁へ玄関ドアを自動補完して `CIRC-001` 失敗を回避。
   - **居室採光 1/7（`LAW-002`）窓サイズ自動調整**: 居室の外壁窓が採光 1/7 を下回り、かつ当該外壁に余裕がある場合、Rust コンパイラが窓幅／掃き出し窓サイズ（`sill_height = 0`）を法定目安まで自動拡張補正する。
   - 既存の `OPEN-004` 自動回避（隅寄せ→逆端→中央→引き戸変換）と統合し、差し戻し回数を最小化する。
3. **条件別の骨格 Few-shot 動的注入（代表 5 パターン）**:
   - 固定 1 例のみの `architectural_guide.md` に加え、Stage 1 算出の「接道方位 × 階数 × 規模」に応じた **代表 5 パターン（南接道総2階・北接道総2階・東西接道2階・部分2階・平屋）のうち該当 1 パターンのみ** の黄金比グリッド骨格を Stage 2/3 へ動的注入する（トークン増を抑えつつ初手品質を安定化）。

### 4.4 既存 `reviewer.rs` 強化（リッチ ASCII・実寸・要望照合・VLM 画像レビュー・条件付き Best-of-N）
1. **短期即効（Slice A）：リッチ ASCII 図＆各室実寸・アスペクト比＆`must_haves` 充足表（Rust 検証＋未検証分離）**:
   - 現行 `render_doc_floor_ascii` が `&BTreeSet::new()` でドア・窓を省略している欠陥を修正し、**ドア（`D`）・窓（`W`）・階段乗降口（`UP`/`DN`）・接道方位ラベル** を埋め込んだ ASCII 図を生成する。
   - 各室サマリに畳数だけでなく **幅×奥行（mm）・アスペクト比・最大内接矩形寸法** を明記する。
   - **`must_haves` 充足表（`RequirementCheckItem`）**: `DesignBrief.must_haves`（上限を 12→20 件へ緩和し、家族構成・家電等の事実も格納して長期会話の記憶抜けを防止）および直近ヒアリング回答を対象に、以下の 2 層で明確に判定を分離する：
     - **Rust 決定論判定（`verified_by_rust: true`）**: 部屋存在（パントリー / WIC / SCL / 1F 主寝室 / 2F トイレ等）、目標坪数、生活動線目標、対面キッチン設備など機械判定できる項目を `Satisfied | Unmet` で確証出力。
     - **AI 自己申告／レビュー判定（`verified_by_rust: false`、「未検証」タグ付き）**: 機械判定できない定性要件のみを分離表示。
   - レビュー AI のプロンプトでは **必須要望（`must_haves`）の未充足を `ReviewIssueSeverity::Critical`** として扱うよう明示し、要望の黙殺を確実に弾く。
2. **選択中要素コンテキスト注入 & 却下理由フィードバック（Slice A）**:
   - キャンバスで部屋・階段・壁・開口を選択した状態でチャット送信した場合、`AppController` が `selected_element_context`（ID・種別・名称・階・現在寸法）を AI コンテキストへ自動添付し、「ここを広くして」等の指示の曖昧さを解消する（変更範囲の強制ロックは行わず既存ロック機構に委ねる）。
   - 提案却下時にワンクリック理由チップ（`廊下が広い` / `LDKが狭い` / `動線が不自然` / `収納不足` / `階段位置` / `その他`）を任意選択でき、選択理由を次ターンの AI フィードバックへ引き継ぐ（過度な自動好み学習・別台帳は作らない）。
3. **中核連携（Slice B）：新設メトリクスのレポート追記 & 診断メッセージの施主向け平易化**:
   - 階段仕様（コーナー形式・向き・回り段 300mm 踏面）、主要設備＆家具クリアランス（`PLAN-009`）、バルコニー 2m（`LAW-001`）・採光 1/7（`LAW-002`）・2F 水回り直下（`PLAN-008`）・子ども部屋公平性（`PLAN-006`）・目標坪数差分（`PLAN-007`）、動的提案された `LifestyleCirculationGoal` 達成一覧を追記する。
   - `hap-validator::Diagnostic`（または `DiagnosticsViewModel` のルール説明テーブル）に、各ルール ID ごとの **施主向け平易な説明と「なぜ問題か」の 1 文** を Rust 側で一元定義し、UI の「AI に修正依頼」ボタンへ直結させる。
4. **視覚レビュー（Slice C）：Rust Core 簡易 PNG 生成によるマルチモーダル VLM レビュー**:
   - 純 Rust の軽量 2D ラスタライザ（例：`tiny-skia` または SVG→`resvg` 等、Tauri 非依存で GPUI 完全互換）で 1F/2F の簡易平面図 PNG（800×600px 程度）をメモリ内生成し、`LlmRequest.image_attachments` 経由で画像対応レビューモデル（Gemini / Anthropic / OpenAI）へ渡す（非対応プロバイダはテキスト＋リッチ ASCII へ自動フォールバック）。
5. **Best-of-N（Slice C・Evals ゲート付き条件採用）**:
   - BYOK のトークンコスト増を防ぐため既定 OFF（1 案生成）を維持する。Slice B 完了後の `phase19_evals_live_bench.rs` 実測で初手局所解の頭打ちが確認された場合のみ、既存 `ZoningPlanSet` を活用した **任意 ON の「じっくり 2 案比較生成」モード**（廊下階段型 vs リビング階段型など 2 案生成→決定論スコア選抜）を追加する。
6. **非退行判定（`hap-engine`）**: `FloorPlanMetrics` に `stair_spec_violations` / `missing_floor_stair_links` / `circulation_rule_violations` を追加し、`IncrementalPatch` で退行のみ厳格拒否する。
