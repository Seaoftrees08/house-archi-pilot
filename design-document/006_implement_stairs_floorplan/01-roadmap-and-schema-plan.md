# 01. 階段・開口・設備図面実装 & 静的動線・法規検証 & AI Web検索 全体ロードマップ

本書は、**Milestone 1.5 完全完了（PR #12〜#14 / `8152997`：3ステージパイプライン・構造化アクティビティ UI・`DesignBrief`・別モデル レビュー AI 実装済み）** の上に積み上げる品質向上計画の全体構成、段階的実装スライス計画、スキーマ互換方針、およびアーキテクチャ不変条件チェックを定める。

- **企画草案**: [docs/draft.md](../../docs/draft.md)、[docs/m1-5-draft.md](../../docs/m1-5-draft.md)
- **基本設計**: [core-architecture.md](../core-architecture.md)、[in-app-ai-architecture.md](../in-app-ai-architecture.md)
- **先行詳細設計**: [005_plan-milestone1-5-ai-floorplan-quality](../005_plan-milestone1-5-ai-floorplan-quality/01-roadmap-and-evals-plan.md)（実装完了済み）
- **ハーネス正本**: [AGENTS.md](../../AGENTS.md)

---

## 1. M1.5 完了後の残存ギャップ（実画面・コード実測）

| 領域 | 現状の事実（実装箇所） | 品質への影響 |
| :--- | :--- | :--- |
| **階段モデル・検証** | `hap-model::Stair` に昇降方向・上がり口/降り口・回り方向・コーナー種別がない（`crates/hap-model/src/document.rs`）。`BlueprintStair` の向き情報もコンパイル時に破棄され、`step_count=14`, `tread_depth=220` が固定値。複数階で階段 0 本チェック・法規寸法チェック・厳密乗降口チェック・階段床面積算入も欠落。 | 昇降不能な階段や階段なし 2 階建てが通過し、延床・概算面積もズレる。 |
| **階段 2D 描画** | `FloorplanCanvas.tsx` で 1F 階段は紫の半透明ポリゴン 1 枚のみ。踏面線・踊り場・回り段・`UP`/`DN` 矢印・切断線・2F 投影なし。 | 階段の成立性・昇降方向・2F 降り口が図面から視認できない。 |
| **窓・玄関等の開口描画** | `FloorplanCanvas.tsx` で建具は壁を欠き込まず単色線 1 本のみ。玄関ドア・勝手口・掃き出し窓・腰高窓・高窓・FIX窓の視覚的区別がない。 | 外壁の入口・採光計画・出入可能な掃き出し窓が一目で判別できない。 |
| **住宅設備・家具のスケール感** | キッチン・トイレ・洗面化粧台・洗濯機・浴室の永続モデルと 2D 記号、および LDK/寝室の家具スケール視覚ガイド（ダイニング・ソファ・ベッド・机）が未実装。 | 対面キッチン成立性や部屋の広さ・サイズ感を判断できず、Milestone 2 の 3D モデリングへ渡す設備データもない。 |
| **図面視認性・上下階比較** | 2F 表示時に 1F 壁・水回り・階段の透かし表示がなく、外周寸法線（mm/間）や建ぺい率・容積率・階別坪数の常時表示もない。 | `STRUCT-001` 壁ズレや 2F 水回り直下（LDK/寝室上）、目標坪数超過を図面上で即座に把握できない。 |
| **静的動線・法規・反復修正** | ① `PLAN-003` / `compute_circulation_hops` は各階単独グラフのみ（玄関→全室到達・玄関外壁ドア・扉有無・生活動線目標評価が未整備）。<br>② バルコニー 1m/2m 面積算入・居室採光 1/7・子ども部屋公平性・目標坪数乖離・2F 水回り直下・居室最大内接矩形が未検証。<br>③ 手動レビューが生 mm パッチ（`IncrementalPatchOnly`）になっており、前回 Blueprint が保持されず、レビュー AI への ASCII 図にもドア・窓・各室実寸が欠落している。 | 孤立バルコニー・過大バルコニー・不公平な子ども部屋・目標坪数超過・2F トイレの LDK 真上配置がすり抜け、80 点の間取りを 95 点へ追い込みにくい。 |
| **AI チャットの Web 検索** | `crates/hap-ai/src/providers/` に Web 検索・URL 取得ツールが存在しない。 | 最新トレンド・補助金・特定家電/家具（例：乾燥機・収納棚）や最新メーカー設備の外寸を参照できない。 |
| **AI モデル設定・レビュー起動 UX** | `AiSettingsModal.tsx` が 1 プロバイダ = 1 ID 上書き前提かつ縦長 1 枚構成で、レビュー AI 設定がスクロール下に隠れる。手動レビューも事前設定必須でその場でモデルを選べない。 | 1 つの API キー（例：Google AI Studio）で `helium` / `hydrogen` / `neon` 等を複数登録しづらく、別モデルレビューの試行回数が下がる。 |

---

## 2. 確定方針（M1.5 実装済み基盤との統合前提）

1. **既存 M1.5 基盤を最大活用し重複を作らない**:
   - 1.5a-2 実装済みの `AiActivityItem`（`AiActivityGroup.tsx`）・`hap-storage` マイグレーション基盤をそのまま拡張利用する。
   - 1.5b 実装済みの `DesignBriefPanel.tsx`（左サイドバー「設計方針」タブ）・`PlanQualityScore`（7 軸スコアラー）・`reviewer.rs`（`build_reviewer_input_report`）へ動線方針 UI・新規減点・実測レポートを統合する。
2. **`SCHEMA_VERSION = 3` 昇格（既存 v1/v2 透過マイグレーション拡張）**:
   - M1.5a-2 で導入済みの `SCHEMA_VERSION = 2` を `3` へ昇格し、既存の `migrate_project_json` に `1 | 2 => ...` の最小追加だけで v1 / v2 `.hap-savefile` を透過読込する（旧 v2 バイナリには `UnsupportedSchemaVersion(3)` で安全案内）。
3. **階段 5 種コーナー＆9 プリセット**: 直階段 / L字 / U字に対し、`FlatLanding`, `SplitLanding2`, `Winder2Per90`（2/4段回り）, `Winder3Per90`（3/6段回り）, `MidLanding` をサポートし、`step_count`（蹴上げ段数）および回り段の「有効幅狭い端から 300mm 位置実測踏面 `>= 150mm`」を静的検証する。
4. **主要住宅設備（Milestone 2 3D モデリング対応）＋ 家具スケール視覚ガイド**:
   - **キッチン**（5 形状対応データ型・定番プリセット）・**洗面所**（定番間口＋洗濯機パン）・**トイレ**（タンクあり/タンクレス識別＋手洗い有無）・**浴室**（1616/1620 等）を `Floor.fixtures: Vec<Fixture>` として永続モデル化（3D 寸法・基準点・L字勝手・II型通路幅保持）。
   - LDK・主寝室・子ども室でのスケール確認用として、**主要家具スケール視覚ガイド（ダイニング・ソファ・ベッド・机）** をスコア・診断非連動のトグル表示で提供する。
5. **全館静的動線＋生活動線動的提案＋法規・バランス 6 ルール**:
   - 玄関外壁ドア必須（`CIRC-001`）・**玄関から全室アクセス必須（`PLAN-003` 正本統一）**・個室/水回りの扉必須（`CIRC-003`）を `Error` とする。
   - 浴室↔洗面直結（`CIRC-002`）は **推奨（`Warning`）** とし、ユーザーからの分離指示（AI 反映＋`DesignBriefPanel` 手動チェックボックス）で許容。
   - AI が生活スタイルから定番テンプレートベースで生活動線シナリオ（帰宅手洗い・買物搬入・トイレ→洗面等）を動的提案し、Rust Core が静的に距離・経由室数・成否を検証。
   - 法規・バランス **6 ルール**（`LAW-001` バルコニー 1m/2m 面積算入、`LAW-002` 居室採光 1/7 簡易目安、`PLAN-006` 子ども部屋公平性、`PLAN-007` 目標坪数乖離、`PLAN-008` 2F 水回り直下〔LDK/寝室上〕、`PLAN-009` 居室最大内接矩形クリアランス）を追加する。
6. **手動レビュー Blueprint 化・前回 Blueprint 保持 ＆ レビュー AI 強化**:
   - `PendingProposal` と `ProjectDocument.last_compiled_blueprint` に直前 Blueprint を保持し、手動レビューおよびチャット反復修正を `Stage3Blueprint` で再コンパイル可能にする（累積劣化ドリフト防止付き）。
   - 既存レビュー AI（`reviewer.rs`）へ **リッチ ASCII 図・各室実寸/アスペクト比・`must_haves` 充足表（Rust 確証 vs AI 未検証分離）**、さらに Slice C で **Rust Core（`hap-ai` 内）生成の 1F/2F 簡易 PNG 画像** を供給する。
7. **2D 図面視認性刷新 & AI Web 検索 & AI モデル設定 UI**:
   - 階切替セグメントボタン（`[1F] [2F] [+]`）、壁欠き込み開口、2F 表示時の **下階透かし（オニオンスキン）**、外周 **寸法線（mm / 間）**、ステータスバーでの **階別坪数・建ぺい率/容積率常時表示** を実装する。
   - 独立スライスとして AI モデル複数登録設定 UI・レビュー時モデル選択ダイアログ（Slice A）および安全隔離付き Web 検索基盤（Slice D）を追加する。

---

## 3. 全体実装スライス構成（Slice A → B-1 → B-2 → B-3 → C → D）と Evals 実測ゲート

メガ PR 化を防ぎ、Evals（`crates/hap-ai/tests/phase19_evals_live_bench.rs` の `E-01`〜`E-08`）での因果分離とレビュー品質を保つため、**Slice B を B-1 / B-2 / B-3 の 3 独立スライスへ分割した全 6 スライス構成** とする。各スライス前後で「合格率（目標 `>= 80%`）・平均スコア・リトライ回数・トークン消費」を比較検証する。

```mermaid
flowchart TD
    SA["Slice A (最速即効・レビュー覚醒＆設定/操作UX)\n1APIキー複数モデル登録・レビューモデル選択・階切替ボタン化\n手動レビューStage3Blueprint化・リッチASCII/実寸・must_haves充足表\n意味のある差分プレビュー(面積/スコア差・前後切替)・選択要素AI連携・却下理由チップ"]
    SB1["Slice B-1 (階段・開口・図面視認性・面積算入)\nSCHEMA_VERSION=3(v1/v2透過互換)・階段5種コーナー・STAIR-001~003・厳密STRUCT-003\n階段/バルコニー1m・2m面積算入・壁欠き込み開口7種・下階透かし・外周寸法線・法規比率バー"]
    SB2["Slice B-2 (全館静的動線・法規・AIコンパイラ自動補正)\nBuildingCirculationGraph・PLAN-003統合・CIRC-001~004・生活動線テンプレート検証\nLAW-001,002・PLAN-006~009・前回Blueprint保持・Stage1坪数矛盾解消・コンパイラ自動補正・骨格Few-shot\n診断平易化＆AI修正依頼ボタン"]
    SB3["Slice B-3 (主要住宅設備モデル・家具視覚ガイド)\nFixture永続モデル(M2 3D対応)・定番設備プリセットUI・2D設備記号\n家具スケール視覚ガイド(スコア/診断非連動)"]
    SC["Slice C (空間構成の飛躍)\nhap-ai側1F/2F簡易PNG生成(ASCIIラベル+凡例)によるVLMレビュー\n[Evalsゲート条件採用] 任意2案比較生成モード(Best-of-N・既定OFF)"]
    SD["Slice D (外部最新情報参照)\nAIチャットWeb検索(既定オプトイン)・URL取得・DNS Rebinding/SSRF/インジェクション隔離・引用UI"]

    SA --> SB1
    SB1 --> SB2
    SB1 --> SB3
    SB2 --> SC
    SA --> SD
```

| スライス | 想定ブランチ / 主な対象クレート | 詳細設計書 | 完了ゲート |
| :--- | :--- | :--- | :--- |
| **Slice A** | `app/slice-a-review-ux-and-blueprint-revise`<br>`hap-ai`, `hap-app-api`, `hap-tauri`, `frontend` | [06](./06-ai-model-settings-and-review-dialog.md), [03 §4.2, §4.4](./03-static-circulation-and-stair-validation.md), [04 §1.5, §3.3](./04-2d-floorplan-ui-and-test-plan.md) | 1 API キー複数モデル登録 ＋ `AiSettings::validate()` 必須化 ＋ レビューモデル選択ダイアログ ＋ 階切替ボタン ＋ 手動レビュー Blueprint 化 ＋ リッチ ASCII / `must_haves` 充足表 ＋ 差分プレビュー要約・前後切替 ＋ 選択連携・却下チップ |
| **Slice B-1** | `app/slice-b1-stairs-openings-and-areas`<br>`hap-model`, `hap-geometry`, `hap-storage`, `hap-estimator`, `hap-validator`, `hap-app-api`, `frontend` | [02 §1〜2, §4](./02-stair-model-and-geometry-engine.md), [03 §1](./03-static-circulation-and-stair-validation.md), [04 §1.1〜1.2, §1.4, §2.1〜2.2, §2.4, §3.1](./04-2d-floorplan-ui-and-test-plan.md) | `SCHEMA_VERSION=3`（v1/v2透過互換）＋ 階段 5 種＆300mm 踏面実測 ＋ `STAIR-001〜003`・厳密 `STRUCT-003` ＋ 階段/バルコニー 1m・2m 面積算入 ＋ 壁欠き込み開口 7 種 ＋ 下階透かし・外周寸法線・法規比率バー |
| **Slice B-2** | `app/slice-b2-circulation-laws-and-compiler`<br>`hap-model`, `hap-validator`, `hap-engine`, `hap-ai`, `hap-app-api`, `frontend` | [03 §2〜4](./03-static-circulation-and-stair-validation.md), [04 §1.4, §3.3](./04-2d-floorplan-ui-and-test-plan.md) | `BuildingCirculationGraph` ＋ `PLAN-003`/`CIRC-001〜004` ＋ 生活動線テンプレート検証 ＋ `LAW-001,002` / `PLAN-006〜009` ＋ 前回 Blueprint 保持・Stage 1 矛盾解消・コンパイラ自動補正・骨格 Few-shot ＋ 診断平易化＆AI 修正依頼 ＋ 実測 Evals 非劣化確認 |
| **Slice B-3** | `app/slice-b3-fixtures-and-furniture-guide`<br>`hap-model`, `hap-geometry`, `hap-engine`, `hap-app-api`, `frontend` | [02 §3](./02-stair-model-and-geometry-engine.md), [04 §1.3, §2.3, §3.2](./04-2d-floorplan-ui-and-test-plan.md) | `Fixture` 永続モデル（origin/L字勝手/II型通路幅・ロック保護）＋ 定番設備プリセット UI ＋ 2D 設備記号 ＋ 家具スケール視覚ガイド（スコア非連動） |
| **Slice C** | `app/slice-c-vlm-review-and-evals`<br>`hap-ai`, `hap-app-api`, `frontend` | [03 §4.4](./03-static-circulation-and-stair-validation.md) | `hap-ai` 内（`hap-geometry` 非依存）の 1F/2F 簡易 PNG 生成（ASCII 短縮記号＋テキスト凡例）＋ マルチモーダル VLM レビュー（非対応モデル自動フォールバック）。※ Best-of-N は Slice B-2 実測 Evals ゲート通過時のみ任意（既定 OFF）モードで導入 |
| **Slice D** | `app/slice-d-ai-web-search`<br>`hap-ai`, `hap-app-api`, `frontend` | [05](./05-ai-web-search-and-browser-design.md) | ネイティブ検索（既定 OFF オプトイン）/ BYOK 検索（Tavily/Brave）/ `web_fetch` DNS Rebinding・SSRF・インジェクション隔離テスト ＋ `AiActivityItem` / 引用 UI 確認 |

※ 先行設計 [005_plan-milestone1-5-ai-floorplan-quality](../005_plan-milestone1-5-ai-floorplan-quality/02-validator-profiles-and-plan-rules.md) §3.2 の「`Stair` スキーマ不変」は `AGENTS.md` §1 の新番号優先ルールに従い、本設計 `006_` で正式拡張する。

### 計画上の意図的な不採用・条件付き採用（過剰設計・リスク回避）
- **常時デフォルトの Best-of-N（毎回 2〜3 案並列生成）は不採用**: BYOK 課金・待ち時間増を避けるため既定は 1 案生成を維持。Slice B-2 実測 Evals で初手局所解の頭打ちが確認された場合のみ Slice C で任意 ON モードとして導入する。
- **家具自動配置結果の `PLAN-009` スコア減点直結は不採用**: L 字 LDK 等の自動家具配置は脆く False Positive で良い間取りを壊すリスクがあるため、家具ガイドは人間確認用の視覚ガイドに専念させ、`PLAN-009` は純幾何の最大内接矩形判定へ分離する。
- **Web 検索の OS 既存ブラウザ CDP 連携（旧 Phase 5B）は不採用**: 保守負荷過大かつページ内 JS による SSRF 防御迂回リスクが生じるため除外し、JS ページが必要な場合は API 側完結の Tavily Extract に限定する。
- **別スキーマ「要件台帳」＋履歴自動要約 LLM 圧縮は不採用**: `DesignBrief` / `CirculationPreferences` との二重管理・毎ターン追加コストを避け、`MAX_DESIGN_BRIEF_MUST_HAVES = 20`（`avoid_list` は 12 維持）の定数分離で代替する。
- **Stage 2 / Stage 3 ごとのモデル・思考深度マトリクス設定・UI からの Eval 書き出し・案 A/B/C 並列分岐管理は不採用**: 設定簡素化とスコープ集中を優先。
- **参考図面・手描きスケッチ画像入力は Slice C 後続へ分離**: VLM レビュー基盤安定後の独立 PR とする。

---

## 4. スキーマ互換方針（`SCHEMA_VERSION: 2 → 3`）

| 対象型 | 追加フィールド | 導入スライス | Serde 属性 | 互換性保証 |
| :--- | :--- | :---: | :--- | :--- |
| `Stair` | `entry_side`, `exit_side`, `turn_direction`, `corner_style` | B-1 | `#[serde(default, ...)]` | v1/v2 ファイルは `None / Default` で透過読込 |
| `ProjectDocument` | `circulation_preferences: CirculationPreferences`, `last_compiled_blueprint: Option<StoredBlueprintSnapshot>` | B-2 | `#[serde(default, skip_serializing_if = ...)]` | v1/v2 ファイルは既定値/`None` で透過読込 |
| `Floor` | `fixtures: Vec<Fixture>` | B-3 | `#[serde(default, skip_serializing_if = "Vec::is_empty")]` | v1/v2 ファイルは空配列で透過読込 |
| `LockSet` | `locked_fixtures: BTreeSet<FixtureId>` | B-3 | `#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]` | v1/v2 ファイルは空集合で透過読込 |
| `AiSettings` | `web_search: WebSearchSettings`（`ai-settings.json`） | D | `#[serde(default)]` | 旧設定ファイルは既定値（検索 OFF）で透過読込 |

- Slice B-1 で `hap-model::SCHEMA_VERSION` を `2 → 3` へ昇格し、既存 `crates/hap-storage/src/lib.rs` の `migrate_project_json` を `1 | 2 =>` で昇格する最小拡張のみ行う（Slice B-2 / B-3 の追加フィールドも v3 の省略可能フィールドとして無衝突収容）。

---

## 5. アーキテクチャ不変条件チェック（`design-doc-check`）

| 不変条件（[AGENTS.md](../../AGENTS.md) §4） | 適合 | 根拠箇所 |
| :--- | :---: | :--- |
| **1. Rust Core 集約** | 適合 | `Stair`/`Fixture`/`CirculationPreferences`/`StoredBlueprintSnapshot` モデル、5種階段ジオメトリ、設備カタログ＆家具視覚ガイド算出、開口分類、全館動線・生活動線・法規 6 ルール検証、階段/バルコニー 1m・2m 面積算入、`AiSettings::validate()` 自動レビューモデル必須化、`hap-ai` 内 PNG 生成（`hap-geometry` 非汚染）、Web 検索・DNS Rebinding/SSRF 防御すべてを Rust クレートへ集約（[02](./02-stair-model-and-geometry-engine.md), [03](./03-static-circulation-and-stair-validation.md), [05](./05-ai-web-search-and-browser-design.md), [06](./06-ai-model-settings-and-review-dialog.md)）。 |
| **2. 薄い Tauri UI（将来 GPUI 載せ替え）** | 適合 | UI は ViewModel DTO（`SiteRatioSummaryDto` は `hap-validator` と算出共通化）の SVG 描画と `PatchBatch` / `UiCommand` 送信のみ。Web 検索・レビューモデル検証も Rust Core 側で完結させ、Tauri 層へ業務ロジックを漏らさない（[04](./04-2d-floorplan-ui-and-test-plan.md), [05](./05-ai-web-search-and-browser-design.md), [06](./06-ai-model-settings-and-review-dialog.md)）。 |
| **3. 3D ビューワー別プロセス分離** | 適合 | `Stair` の向き・コーナー種別および `Fixture` の基準点 `origin`・L字勝手・II型通路幅・バリアント・3D 寸法が一意復元可能な形で `live-scene.json` へ出力され、Milestone 2 の Godot 3D モデリングへ無破壊連携する（[02 §3.1, §3.4](./02-stair-model-and-geometry-engine.md)）。 |
| **4. プラグイン境界** | 適合 | `ProjectDocument` 単一モデル構造および `plugin_extensions` 名前空間境界を変更しない。 |
| **5. アプリ内 AI 安全装置** | 適合 | AI の間取り・設備・動線目標変更はすべて Rust 検証・ロック保護（到達階 `Void` ロック時の階段移動拒否含む）・差分プレビュー・人間承認を通過。Web 取得は CDP 除外＋DNS Rebinding/SSRF 防御＋Untrusted 隔離を徹底する（[03](./03-static-circulation-and-stair-validation.md), [04 §3.1](./04-2d-floorplan-ui-and-test-plan.md), [05 §4](./05-ai-web-search-and-browser-design.md)）。 |
