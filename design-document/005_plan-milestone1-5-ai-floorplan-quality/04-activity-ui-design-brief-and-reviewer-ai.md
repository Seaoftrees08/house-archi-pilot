# 04. アクティビティ UI・設計方針パネル（`DesignBrief`）・別 AI レビュー詳細設計（Phase 1.5a-2 / 1.5b）

本書は、Phase 1.5a-1 の品質コア基盤の上に積み上げる **Phase 1.5a-2（VS Code / Antigravity 風アクティビティ UI 刷新）** および **Phase 1.5b（左サイドバー設計方針 `DesignBrief` ＋ 別 AI レビュー機能）** のデータモデル・IPC 契約・UI 仕様・検証計画を定める。

---

## 1. Phase 1.5a-2：構造化アクティビティ UI ＆ 旧 `plan_layout_steps` 完全整理

### 1.1 データモデル（`crates/hap-model/src/document.rs`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AiActivityKind {
    Thinking,
    ToolCall,
    Validation,
    Retry,
    Compile,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AiActivityStatus {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiActivityItem {
    pub id: String,
    pub kind: AiActivityKind,
    pub status: AiActivityStatus,
    /// 薄いミュート文字の 1 行表示用サマリ（例: "Thought for 7s", "面積バジェットを計算 (1F: 10x8)"）。
    pub summary: String,
    /// `>` クリックで展開する詳細テキスト（思考要約・計算結果・違反診断・ASCII グリッド等）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// 差分・成果バッジ（例: "+12部屋 +24壁", "0エラー"）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}
```

#### `AiChatMessageRecord` 拡張と永続化ガード（クレート責務境界・必須制約）
- `AiChatMessageRecord` に以下を追加する：
  ```rust
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub activities: Vec<AiActivityItem>,
  ```
- **サニタイズ＆トリミングの実行責務（`hap-storage` へ秘密依存を持ち込まない）**：
  - `hap-storage` は `CredentialStore`（`secrets`）を知らないため、`sanitize_secrets(..., &secrets)` は **`hap-ai`（`AiActivityUpdated` 発行直前および `DetachedAiOutcome` 組み立て時）** で必ず適用する。
  - サイズ制限トリミングは `hap-ai` 側で適用し、さらに **`hap-app-api`（`AiChatMessageRecord` 追記時）** でも最終防御として再強制する。
- **サイズ上限と超過時切り詰めルール**：
  - `summary`: 最大 **200 文字**、`badge`: 最大 **48 文字**、`detail`: 最大 **2,000 文字**（UTF-8 文字境界を壊さない `chars().take(...)` で末尾に `...` 付与）。
  - 1 メッセージあたり `activities`: 最大 **32 件**。32 件を超過した場合は最新のコンパイル結果・エラー診断を落とさないよう **「先頭 4 件 ＋ 省略マーカー 1 件（`"... N件を省略"`）＋ 末尾最新 27 件」** を保持する。

### 1.2 イベント契約（`AiProgress` 完全置換）・思考要約取得元・非ストリーミング先行方針
- **`DomainEvent::AiProgress` の処遇確定**: Phase 1.5a-2 で **`DomainEvent::AiProgress` を `DomainEvent::AiActivityUpdated { session_id: String, run_id: String, item: AiActivityItem }` へ完全置換** する（二重イベント管理を廃止し、既存テスト `phase11_ipc_tests.rs` / `phase18_multi_session_tests.rs` / `phase18.test.tsx` を新イベント契約へ移行する）。
- **思考要約の取得元（プロバイダ対応とフォールバック）**:
  - `LlmResponse` に `#[serde(default)] pub thinking_summary: Option<String>` を追加する（[03 §1.5.1](./03-three-stage-pipeline-and-blueprint-compiler.md) と統一）。
  - `crates/hap-ai/src/providers/gemini.rs`（`thought == true` パーツ）および `anthropic.rs`（`type == "thinking"` ブロック）で、従来破棄していた思考ブロックを結合・サニタイズして `thinking_summary` へ格納する。
  - 思考ブロックを返さないプロバイダ（標準 OpenAI / LocalLlm / CLI 等）で `thinking_summary == None` の場合は `AiActivityItem.detail = None` とし、フロントエンドは展開矢印 `>` を非表示にして `Thought for Xs` のみ表示する。
- **1.5a-2 初期スコープ（非ストリーミング先行）**:
  - LLM リクエスト開始時に `kind: Thinking, status: Running, summary: "Thinking"` を発行し、フロントエンド側でリアルタイムに経過秒数をカウントアップ（`Thinking for Xs`）する。
  - 応答受信時に `status: Completed, summary: "Thought for Xs", detail: thinking_summary, duration_ms: Some(...)` を発行して自動折りたたみへ遷移させる。
  - 全プロバイダの SSE 逐次文字ストリーミング（思考中のライブテキスト流れ込み表示）は **後追い拡張** とし、`AiActivityUpdated` の同一 `id` に対する `detail` 追記で UI 側を無改修のまま対応できる契約にしておく。

### 1.3 `AiChatPanel.tsx` UI 仕様（VS Code / Antigravity 準拠）
- **実行中**:
  - 親サマリ行（例：`間取りを設計中... 24s v`）を展開表示し、配下に完了済みイベントを薄いミュート文字（`Thought for 7s >`、`面積バジェットを計算 (1F: 10×8 / 2F: 8×7) >`）で 1 行ずつ並べる。
  - 現在実行中の行（`status === "running"`）は末尾にスピナー／経過秒数付きで表示する（将来 SSE 拡張時は `kind === "thinking"` の実行中枠を自動展開＋上端フェード表示）。
- **完了時（自動折りたたみ＆履歴保持）**:
  - 思考ターンが終わった瞬間に `Thought for Xs >` へ自動折りたたみ。
  - 一連の実行が完了して応答／差分カードが出たら、親サマリ行ごと 1 行（例：`間取りを設計しました 39s >`）へ自動折りたたみしてチャットメッセージ直上に保持する（ユーザーが `>` をクリックすればいつでも展開し、さらに各子行の `>` で思考要約や ASCII グリッド・エラー修正履歴を確認可能）。

### 1.4 旧 `plan_layout_steps` の完全整理
- Phase 1.5a-1 で新規生成の標準経路が 3 ステージへ移行済みであるため、Phase 1.5a-2 で `plan_layout_steps` ツール定義・固定ステップ実行ループをシステムプロンプトおよびランタイムから廃止し、コードベースを簡潔化する（関連テストは新 3 ステージのアクティビティ検証テストへ置換）。

---

## 2. Phase 1.5b（方針 C）：設計思想 7 軸 `DesignBrief` ＆ 左サイドバー UI

### 2.1 データモデル（`crates/hap-model/src/document.rs`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DesignPrincipleAxis {
    ZoningAcoustics,    // 1. 暮らしの役割・音でエリア分け
    DailyCirculation,   // 2. 生活動線・家事動線
    PassiveSite,        // 3. 土地・太陽・風・周囲の視線（日射取得/遮蔽含む）
    StructureCost,      // 4. 頑丈さ・費用・無駄のなさ（直下率・箱形・廊下最小）
    SpatialComfort,     // 5. 広さの感じ方・居心地（視線の抜け・天井高）
    StorageFirst,       // 6. 適所収納先行
    FutureFlexibility,  // 7. 数十年先の変化・将来 1F 完結
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignBrief {
    /// 7 軸の重複なし全順序（先頭が最優先＝1 位、末尾が 7 位）。
    pub priority_ranking: Vec<DesignPrincipleAxis>,
    /// 必須要望の簡潔なタグ・短文（最大 12 件・各 80 文字以内）。
    #[serde(default)]
    pub must_haves: Vec<String>,
    /// 避けたい事項の簡潔なタグ・短文（最大 12 件・各 80 文字以内）。
    #[serde(default)]
    pub avoid_list: Vec<String>,
    /// 競合時の判断基準要約（最大 240 文字）。
    #[serde(default)]
    pub tradeoff_summary: String,
}
```

- `ProjectDocument` への追加：
  ```rust
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub design_brief: Option<DesignBrief>,
  ```
- コンテキスト注入時のトークン量：約 150〜300 トークン（`DesignBrief` JSON のみ毎ターン注入。長文議事録は `ai_sessions` に留める）。

### 2.2 `DesignBrief` と Rust 決定論チェック・スコアラーの連動表
`priority_ranking` の上位（1〜2 位）にある軸に応じて、`hap-validator` / `calculate_area_budget` / `score_floorplan_quality` が決定論的にパラメータを切り替える：

| 上位（1〜2 位）の軸 | Rust 側の決定論的連動内容 |
| :--- | :--- |
| `StructureCost` | 廊下上限を `20% → 15%` へ厳格化、直下率（2F 壁の 1F 直上率）スコア重み 2 倍、外周凹凸（角数）ペナルティ強化 |
| `StorageFirst` | 推奨収納率を `10% → 14%` へ引き上げ、玄関/キッチン/寝室に隣接する `Storage` 有無を採点 |
| `DailyCirculation` | ドア接続グラフ上で `Entrance→Washroom→Living` および `Kitchen→Washroom` の最短ホップ数を計測・採点 |
| `PassiveSite` | `Living` / `Bedroom` が Rust 算出の `primary_daylight_side`（南面等）外壁に接しているか・2 面窓有無を採点 |
| `ZoningAcoustics` | 寝室と浴室/トイレの騒音隣接（`PLAN-005C`）および LDK と寝室の直接隣接の減点重み 2 倍 |
| `FutureFlexibility` | 1F 居室（主寝室候補）有無・主要ドア有効幅 `>= 780〜850mm` を採点 |
| `SpatialComfort` | LDK 対角 2 面窓・吹抜または天井高変化（`ceiling_height_override`）の有無を採点 |

### 2.3 左サイドバー「設計方針（Brief）」UI・`PatchOp`・不変条件・承認状態契約
- **ActivityBar / LeftSidebar / uiStore 契約（現行 UI 整合）**:
  - 現行 [ActivityBar.tsx](../../frontend/src/layout/ActivityBar.tsx) の上部 3 アイコン（`outline`, `palette`, `site`）のうち、左サイドバー切替アイコン群（`outline`, `palette`）の **3 番目として `brief`（設計方針）を追加**する（上部全体では 4 アイコン：`outline` / `palette` / `brief` / `site`）。
  - `useUiStore` の `leftSidebarTab` 型を `"outline" | "palette" | "brief"` へ拡張する。
  - [LeftSidebar.tsx](../../frontend/src/layout/LeftSidebar.tsx) のタブを `階層` / `パーツ` / `設計方針` の 3 タブ構成へ拡張し、**「左：設計方針」「中央：2D 間取り」「右：AI チャット」** の同時表示を実現する。
- **ワンショット・プリセットボタン（状態二重管理禁止）**:
  - 左サイドバー上部に 4 つのワンショットボタンを配置する：
    - `コスパ・合理性重視`（`StructureCost → StorageFirst → DailyCirculation ...`）
    - `家事ラク回遊重視`（`DailyCirculation → StorageFirst → ZoningAcoustics ...`）
    - `日射・パッシブ重視`（`PassiveSite → SpatialComfort → ZoningAcoustics ...`）
    - `将来 1F 完結重視`（`FutureFlexibility → ZoningAcoustics → DailyCirculation ...`）
  - **「選択中プリセット」の enum 状態は一切持たない**。ボタンを押すと `priority_ranking`（1〜7 位配列）を上書きするだけのワンショット適用に徹し、直後から人間が ↑↓ ボタンで自由に微調整できる。
- **`PatchOp::UpdateDesignBrief` と不変条件・ロック方針**:
  - `hap-engine` の `PatchOp` に **`PatchOp::UpdateDesignBrief { brief: Option<DesignBrief> }`** を追加する。
  - `ProjectDocument::validate_invariants()` 検証ルール（`design_brief` が `Some(b)` のとき）：
    - `b.priority_ranking.len() == 7` かつ 7 軸すべて重複なし（違反時エラーコード `HAP-MODEL-130`）
    - `b.must_haves.len() <= 12`・各 `<= 80` 文字、`b.avoid_list.len() <= 12`・各 `<= 80` 文字、`b.tradeoff_summary.chars().count() <= 240`（違反時エラーコード `HAP-MODEL-131`）
  - **ロック方針**: `DesignBrief` は部材ロック（`LockSet`）対象外とし、AI からの変更は**人間承認制（`WaitingForApproval`）のみ**で保護する（人間による手動編集は即時適用＋Undo/Redo 対象）。
- **`propose_design_brief` の承認状態契約（既存 `WaitingForApproval` 共通化）**:
  - 新規ワークフロー状態や別承認コマンドは新設しない。AI が `propose_design_brief` を呼んだ場合、**`PatchOp::UpdateDesignBrief` 1 件のみを含む `PatchBatch` として既存の `AiWorkflowState::WaitingForApproval(PendingProposal)` に乗せる**。
  - これにより承認・却下・楽観ロック（`base_revision`）・冪等性キー・Undo/Redo の Core 経路を 100% 共通化する。UI 側（`AiDiffPreviewCard.tsx`）のみ、`operations` が `update_design_brief` 単独の場合に「設計方針の更新提案カード（優先順位・必須タグの前後差分＋[承認] / [却下]）」を出し分ける。

---

## 3. Phase 1.5b（方針 D）：設計 AI × レビュー AI の壁打ちレビュー機能

### 3.1 `AiSettings` 拡張（`crates/hap-ai/src/settings.rs`）

```rust
pub struct AiSettings {
    pub active_profile_id: Option<String>,
    pub profiles: Vec<ProviderProfile>,
    pub registered_secret_keys: Vec<String>,
    pub max_retries: u8,
    /// 自動壁打ちレビューの有効/無効（既定: false＝手動トリガー既定）。
    #[serde(default)]
    pub reviewer_enabled: bool,
    /// レビュー AI に使用する登録済みプロファイル ID（既存 Vault をそのまま流用）。
    #[serde(default)]
    pub reviewer_profile_id: Option<String>,
    /// 自動壁打ち有効時の最大ラウンド数（既定: 1、許容範囲: 1..=2）。
    #[serde(default = "default_reviewer_max_rounds")]
    pub reviewer_max_rounds: u8,
}
```

- **バリデーション**: `reviewer_max_rounds` が `1..=2` の範囲外なら `AiSettingsError::InvalidReviewerMaxRounds`、`reviewer_profile_id` が存在しないプロファイル ID を指す場合は `AiSettingsError::UnknownReviewerProfile` を返す。

### 3.2 レビュー AI 出力契約（Read-Only 構造化 JSON：`review_floorplan`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewVerdict { Approve, Revise }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewIssueSeverity { Critical, Major, Minor }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewIssue {
    pub severity: ReviewIssueSeverity,
    pub floor_index: Option<i32>,
    pub room_keys: Vec<String>,
    pub principle_axis: Option<DesignPrincipleAxis>,
    pub description: String,
    pub suggestion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorplanReviewReport {
    pub verdict: ReviewVerdict,
    pub summary: String,
    /// 最大 3 件の具体的な改善指摘。
    pub actionable_issues: Vec<ReviewIssue>,
}
```

### 3.3 実行フロー・セッション競合ガード・採番・退行防止・IPC 契約

1. **起動トリガー（2 経路）と状態・競合ガード**:
   - **既定（手動トリガー）**: `WaitingForApproval` の差分プレビューカードに **「別 AI にレビューさせる」ボタン** を表示（`reviewer_profile_id` 設定済み時に有効）。クリックで新 IPC `request_ai_review(session_id: String)` を呼び、1 ラウンドだけ客観レビュー→（`Revise` なら）設計 AI 修正→Rust 厳格検証を実行する。
   - **`request_ai_review(session_id)` の実行前提ガード（違反時は `AppError` で拒否）**:
     1. 対象セッションが `AiWorkflowState::WaitingForApproval(pending)` かつ現在バックグラウンド実行中でないこと（二重実行防止）。
     2. `ai_settings.reviewer_profile_id` が有効な登録済みプロファイルを指していること。
     3. `pending.base_revision == self.engine.document().revision` であること（古い提案へのレビュー実行を防止）。
     4. `pending.batch.operations` に間取り変更パッチが含まれていること（`PatchOp::UpdateDesignBrief` 単独提案は対象外として拒否し、UI 側も `UpdateDesignBrief` 単独カードではレビューボタンを非表示とする）。
   - **キャンセル統合**: レビュー実行中は対象セッションの既存キャンセルチャンネル（`cancel_ai_prompt(session_id)`）へ登録し、ユーザーがいつでも中断可能とする（中断時は直前の `pending` 提案を破壊せず `WaitingForApproval` へ復帰）。
   - **オプション（自動壁打ち ON）**: 設定画面で `reviewer_enabled = true` にした場合、Blueprint コンパイルが `ValidationProfile::BlueprintFull` を 100% 通過した直後に最大 `reviewer_max_rounds`（1〜2 ラウンド）の壁打ちを自動実行する。
2. **Rust 先行＆Read-Only 制約**:
   - Rust 厳格チェックを通過していない図面ではレビュー AI を呼ばない。
   - レビュー AI へ渡すのは、Rust が算出した **正確な ASCII グリッド・各部屋実測畳数・廊下率・収納率・動線ホップ数・`PlanQualityScore`・`DesignBrief`** のみ（レビュー AI 自身は `PatchOp` / Blueprint を生成しない）。
3. **退行防止（ベストスナップショット保持）と `run_id` / `idempotency_key` 採番**:
   - レビュー前の合格提案（`best_proposal` + `best_score: PlanQualityScore`）を必ず保持する。
   - `verdict == ReviewVerdict::Approve` または `Critical`/`Major` 指摘 0 件なら即終了（`best_proposal` の元の `run_id` / `idempotency_key` を維持）。
   - 設計 AI が修正版を生成したあと、**修正版が `BlueprintFull` 検証に失敗した、または `revised_score.total < best_score.total`（品質退行）となった場合は改悪版を破棄し、`best_proposal`（元の `run_id` / `idempotency_key`）を安全に `WaitingForApproval` へ提示する**（アクティビティ行に「レビュー改善案が検証未達／退行のため最良案を維持」と明記）。
   - **修正版が合格かつ非退行で採用された場合**: 冪等性キャッシュ汚染を防ぐため、**新しい `run_id`（例：`format!("{}-rev{round}", orig_run_id)`）および新しい `idempotency_key`（新規 UUID v4）を採番** して `PendingProposal` を差し替える（`base_revision` は現在ドキュメントのリビジョンを維持）。
4. **UI 連携**:
   - `AiSettingsModal.tsx` に「レビュー AI（客観レビュー）」設定欄（プロファイル選択プルダウン、自動レビュー ON/OFF、最大ラウンド数 1〜2）を追加。
   - レビュー実行と指摘内容は Phase 1.5a-2 の `AiActivityItem`（`kind: Review`）としてチャット画面に表示する。

### 3.4 `PlanQualityScore` 型定義と `ViewModel` 契約（段階拡張：1.5a-1 → 1.5b）
- **Phase 1.5a-1（`hap-model` 変更なし）**: `crates/hap-validator/src/plan_quality.rs` では `total: u8` および `deductions: Vec<PlanQualityDeduction>`（`rule_id`, `points`, `reason` のみ、`axis` なし）を先行実装して 2 層 Evals で使用する。
- **Phase 1.5b（`DesignPrincipleAxis` 導入後）**: `axis` / `axis_scores` フィールドを `#[serde(default, skip_serializing_if = ...)]` で非破壊追加し、左サイドバー「設計方針」パネルへの軸別適合スコア表示およびレビュー退行判定に利用する：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanQualityDeduction {
    pub rule_id: String,
    /// Phase 1.5b で追加（1.5a-1 時点では未定義）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<DesignPrincipleAxis>,
    pub points: u8,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanQualityScore {
    pub total: u8, // 0..=100
    /// Phase 1.5b で追加（1.5a-1 時点では未定義）
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axis_scores: BTreeMap<DesignPrincipleAxis, u8>,
    pub deductions: Vec<PlanQualityDeduction>,
}
```
- `ViewModel`（`crates/hap-app-api/src/lib.rs`）および `frontend/src/api/types.ts` へ以下を追加する（1.5b）：
  - `pub design_brief: Option<DesignBrief>`
  - `pub quality_score: Option<PlanQualityScore>`（ドキュメント変更時に `AppController` が同期再計算して配信）

---

## 4. Phase 1.5a-2 / 1.5b テストケース＆手動受入チェックリスト

| ID | 対象スライス | 検証内容と期待結果 |
| :--- | :---: | :--- |
| `T-20-01` | 1.5a-2 (`hap-model` / `hap-storage`) | `activities` を含む新 `.hap-savefile` の往復一致、および `activities` 欠落の旧ファイル読込成功（後方互換） |
| `T-20-02` | 1.5a-2 (`hap-ai`) | `AiActivityItem.detail` に API キー相当文字列と 5,000 文字長文を入れた場合、`sanitize_secrets` 済みかつ 2,000 文字以内へ安全トリミングされる |
| `T-20-03` | 1.5a-2 (`frontend`) | `AiChatPanel`: 実行中に `Thinking for Xs` が表示され、完了時に `Thought for Xs >` へ自動折りたたみ、クリックで `detail` が展開される |
| `T-21-01` | 1.5b (`hap-model`) | `design_brief: None` の保存時に JSON へキーが出力されず、`Some(brief)` の往復一致と旧ファイル後方互換が通る |
| `T-21-02` | 1.5b (`hap-validator`) | `DesignBrief` で `StructureCost` を 1 位にすると廊下上限が 15% へ厳格化され、`StorageFirst` 1 位で推奨収納率が 14% へ連動する |
| `T-21-03` | 1.5b (`hap-app-api`) | `propose_design_brief` 受信時に `ProjectDocument.design_brief` が即時書き換わらず承認待ちとなり、承認後のみ反映＆Undo 可能 |
| `T-21-04` | 1.5b (`hap-ai`) | レビュー AI が `Revise` を返した際、修正版が退行または `BlueprintFull` 失敗なら改悪版を捨て `best_proposal` を保持して `WaitingForApproval` を返す |
| `T-21-05` | 1.5b (`hap-ai`) | `AiSettings` の旧 JSON 読込時に `reviewer_enabled=false`, `reviewer_profile_id=None`, `reviewer_max_rounds=1` へ安全フォールバック |
| `T-21-06` | 1.5b (`frontend`) | 左サイドバー「設計方針」タブのワンショットプリセット押下で 1〜7 位配列が更新され、続けて ↑↓ ボタンで個別順位変更できる |
| `T-21-07` | 1.5b (`frontend`) | 差分プレビューの「別 AI にレビューさせる」ボタン押下で `request_ai_review` IPC のみが発行される |
| `M-20-01` | 1.5a-2 実機 | 間取り生成時に薄い 1 行アクティビティが順次積み上がり、完了後に折りたたまれ、クリック展開で思考要約と修正経緯を確認できる |
| `M-21-01` | 1.5b 実機 | 左：設計方針／中央：2D 間取り／右：AI チャットの 3 ペイン同時表示で、プリセット適用→微調整→AI 生成の連動を確認できる |
| `M-21-02` | 1.5b 実機 | BYOK 設定で設計 AI と別のプロファイルをレビュー AI に指定し、プレビュー画面から手動レビュー→改善反映が動作することを確認できる |
