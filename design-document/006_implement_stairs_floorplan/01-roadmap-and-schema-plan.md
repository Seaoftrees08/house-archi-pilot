# 01. 階段・開口・設備図面実装 & 静的動線・法規検証 & AI Web検索 全体ロードマップ

本書は、**Milestone 1.5 完全完了（PR #12〜#14 / `8152997`：3ステージパイプライン・構造化アクティビティ UI・`DesignBrief`・別モデル レビュー AI 実装済み）** の上に積み上げる品質向上計画の全体構成、段階的実装計画、スキーマ互換方針、およびアーキテクチャ不変条件チェックを定める。

- **企画草案**: [docs/draft.md](../../docs/draft.md)、[docs/m1-5-draft.md](../../docs/m1-5-draft.md)
- **基本設計**: [core-architecture.md](../core-architecture.md)、[in-app-ai-architecture.md](../in-app-ai-architecture.md)
- **先行詳細設計**: [005_plan-milestone1-5-ai-floorplan-quality](../005_plan-milestone1-5-ai-floorplan-quality/01-roadmap-and-evals-plan.md)（実装完了済み）
- **ハーネス正本**: [AGENTS.md](../../AGENTS.md)

---

## 1. M1.5 完了後の残存ギャップ（実画面・コード実測）

Milestone 1.5（1.5a-1 / 1.5a-2 / 1.5b）により AI パイプライン・進捗 UI・設計方針・別 AI レビュー基盤が整ったが、実画面および現行コードには以下の品質ギャップが残っている。

| 領域 | 現状の事実（実装箇所） | 品質への影響 |
| :--- | :--- | :--- |
| **階段モデル・検証** | `hap-model::Stair` に昇降方向・上がり口/降り口・回り方向・コーナー種別がない（`crates/hap-model/src/document.rs`）。`BlueprintStair` の向き情報もコンパイル時に破棄され、`step_count=14`, `tread_depth=220` が固定値。複数階で階段 0 本チェック・法規寸法チェック・厳密乗降口チェック・階段床面積算入も欠落。 | 昇降不能な階段や階段なし 2 階建てが通過し、延床・概算面積もズレる。 |
| **階段 2D 描画** | `FloorplanCanvas.tsx` で 1F 階段は紫の半透明ポリゴン 1 枚のみ。踏面線・踊り場・回り段・`UP`/`DN` 矢印・切断線・2F 投影なし。 | 階段の成立性・昇降方向・2F 降り口が図面から視認できない。 |
| **窓・玄関等の開口描画** | `FloorplanCanvas.tsx` で建具は壁を欠き込まず単色線 1 本のみ。玄関ドア・勝手口・掃き出し窓・腰高窓・高窓・FIX窓の視覚的区別がない。 | 外壁の入口・採光計画・出入可能な掃き出し窓が一目で判別できない。 |
| **住宅設備・家具のスケール感** | キッチン・トイレ・洗面化粧台・洗濯機・浴室の永続モデルと 2D 記号、および LDK/寝室の家具スケール目安（ダイニング・ソファ・ベッド・机）が未実装。 | 対面キッチン成立性や部屋の広さ・家具配置可否を判断できず、Milestone 2 の 3D モデリングへ渡す設備データもない。 |
| **図面視認性・上下階比較** | 2F 表示時に 1F 壁・水回り・階段の透かし表示がなく、外周寸法線（mm/間）や建ぺい率・容積率・階別坪数の常時表示もない。 | `STRUCT-001` 壁ズレや 2F 水回り直下（LDK/寝室上）、目標坪数超過を図面上で即座に把握できない。 |
| **静的動線・法規・反復修正** | ① `PLAN-003` / `compute_circulation_hops` は各階単独グラフのみ（玄関→全室到達・玄関外壁ドア・扉有無・生活動線目標評価が未整備）。<br>② バルコニー 2m 算入・居室採光 1/7・子ども部屋公平性・目標坪数乖離・2F 水回り直下（LDK/寝室上）が未検証。<br>③ 前回 Blueprint が保持されず部分修正で全体が別物に変わりやすい。また既存レビュー AI に施主要望チェックリストや平面図視覚情報が渡っていない。 | 孤立バルコニー・過大バルコニー・不公平な子ども部屋・目標坪数超過・2F トイレの LDK 真上配置がすり抜け、80 点の間取りを 95 点へ追い込みにくい。 |
| **AI チャットの Web 検索** | `crates/hap-ai/src/providers/` に Web 検索・URL 取得ツールが存在しない。 | 最新トレンド・補助金・特定家電/家具（例：乾燥機・収納棚）や最新メーカー設備の外寸を参照できない。 |
| **AI モデル設定・レビュー起動 UX** | `AiSettingsModal.tsx` が 1 プロバイダ = 1 ID 上書き前提かつ縦長 1 枚構成で、レビュー AI 設定がスクロール下に隠れる。手動レビューも事前設定必須でその場でモデルを選べない。 | 1 つの API キー（例：Google AI Studio）で `helium` / `hydrogen` / `neon` 等を複数登録しづらく、別モデルレビューの試行回数が下がる。 |

---

## 2. 確定方針（M1.5 実装済み基盤との統合前提）

1. **既存 M1.5 基盤を最大活用し重複を作らない**:
   - 1.5a-2 実装済みの `AiActivityItem`（`AiActivityGroup.tsx`）・`hap-storage` マイグレーション基盤をそのまま拡張利用する。
   - 1.5b 実装済みの `DesignBriefPanel.tsx`（左サイドバー「設計方針」タブ）・`PlanQualityScore`（7 軸スコアラー）・`reviewer.rs`（`build_reviewer_input_report`）へ動線方針 UI・新規減点・実測レポートを統合する。
2. **`SCHEMA_VERSION = 3` 昇格（既存 v1/v2 透過マイグレーション拡張）**:
   - M1.5a-2 で導入済みの `SCHEMA_VERSION = 2` を `3` へ昇格し、既存の `migrate_project_json` に `1 | 2 => ...` の最小追加だけで v1 / v2 `.hap-savefile` を透過読込する（旧 v2 バイナリには `UnsupportedSchemaVersion(3)` で安全案内）。
3. **階段 5 種コーナー＆9 プリセット**: 直階段 / L字 / U字に対し、`FlatLanding`, `SplitLanding2`, `Winder2Per90`（2/4段回り）, `Winder3Per90`（3/6段回り）, `MidLanding` をサポートし、回り段の「狭い端から 300mm 位置踏面 `>= 150mm`」を静的検証する。
4. **主要住宅設備（Milestone 2 3D モデリング対応）＋ 家具スケール目安**:
   - **キッチン**（5 形状×主要メーカー標準サイズ）、**洗面所**（標準間口＋洗濯機パン）、**トイレ**（タンクあり/タンクレス識別＋手洗い有無）、**浴室**（1216〜1624）を `Floor.fixtures: Vec<Fixture>` として永続モデル化（3D 寸法・バリアント保持）。
   - LDK・主寝室・子ども室での暮らしやすさ確認用として、**主要家具スケール目安ガイド（ダイニング・ソファ・ベッド・机）** を Rust Core 算出＋トグル表示で提供する。
5. **全館静的動線＋生活動線動的提案＋法規・バランス 5 ルール**:
   - 玄関外壁ドア必須・**玄関から全室アクセス必須**・個室/水回りの扉必須（`Error`）。
   - 浴室↔洗面直結は **推奨（`Warning`）** とし、ユーザーからの分離指示（AI 反映＋`DesignBriefPanel` 手動チェックボックス）で許容。
   - AI が生活スタイルから動的に生活動線シナリオ（例：玄関→洗面、トイレ→洗面、玄関または車付近の勝手口/掃き出し窓→パントリー等）を提案し、Rust Core が静的に距離・経由室数・成否を検証。
   - 法規・バランス 5 ルール（`LAW-001` バルコニー 2m 床面積算入、`LAW-002` 居室採光 1/7 目安、`PLAN-006` 子ども部屋公平性、`PLAN-007` 目標坪数乖離、`PLAN-008` 2F 水回り直下〔LDK/寝室上〕チェック）を追加する。
6. **前回 Blueprint 保持（部分ブラッシュアップ）＆ レビュー AI 強化（要望チェック＋画像レビュー）**:
   - 直前コンパイル済み Blueprint スナップショットを保持し、「8 割維持したまま北側廊下やパントリーだけ直す」部分反復を可能にする。
   - 既存レビュー AI（`reviewer.rs`）へ **施主要望チェックリスト照合** と **Rust Core 生成の 1F/2F 簡易平面図 PNG 画像（マルチモーダル対応モデル時）** を供給する。
7. **2D 図面視認性刷新（開口・下階透かし・外周寸法線・ステータス法規比率）& AI Web 検索 & AI モデル設定 UI**:
   - 壁欠き込み開口表現、2F 表示時の **下階透かし（オニオンスキン）**、建物外周 4 辺の **寸法線（mm / 間）**、ステータスバーでの **階別坪数・建ぺい率/容積率常時表示** を実装する。
   - 独立スライスとして 3 層フォールバック Web 検索基盤（Phase 5）および AI モデル複数登録設定 UI・レビュー時モデル選択ダイアログ（Phase 6）を追加する。

---

## 3. 全体実装スライス構成（Slice A → B → C → D）と Evals 実測ゲート

体感品質の最短改善とリスク最小化のため、機能依存と費用対効果の順に **4 つの独立スライス** へ再編する。各スライス前後で既存の **`crates/hap-ai/tests/phase19_evals_live_bench.rs`（`E-01`〜`E-08`）** を実測比較し、「合格率（目標 `>= 80%`）・平均スコア・リトライ回数・トークン消費」が悪化していないことを定量確認する。

```mermaid
flowchart TD
    SA["Slice A (最速即効・レビュー覚醒＆設定/操作UX)\n1APIキー複数モデル登録・レビューモデル選択・階切替ボタン化\n手動レビューStage3Blueprint化・リッチASCII/実寸・must_haves充足表\n意味のある差分プレビュー(面積/スコア差・前後切替)・選択要素AI連携・却下理由チップ"]
    SB["Slice B (本丸・図面＆建築品質コア)\n階段5種コーナー・2D図面(階段/開口/設備/家具目安/下階透かし/寸法線)\n全館静的動線・生活動線動的提案・法規ルール(LAW/PLAN)・診断平易化＆AI修正ボタン\nStage 1 坪数矛盾解消・Rustコンパイラ自動補正・条件別骨格Few-shot"]
    SC["Slice C (空間構成の飛躍)\nRust側1F/2F簡易PNG生成によるマルチモーダルVLMレビュー\n[Evalsゲート条件採用] 任意2案比較生成モード(Best-of-N・既定OFF)"]
    SD["Slice D (外部最新情報参照)\nAIチャットWeb検索・URL取得・SSRF/インジェクション隔離・引用UI"]

    SA --> SB
    SB --> SC
    SA --> SD
```

| スライス | 想定ブランチ / 対象クレート | 詳細設計書 | 完了ゲート |
| :--- | :--- | :--- | :--- |
| **Slice A** | `app/slice-a-review-ux-and-blueprint-revise`<br>`hap-ai`, `hap-app-api`, `hap-tauri`, `frontend` | [06](./06-ai-model-settings-and-review-dialog.md), [03 §4.2〜4.4](./03-static-circulation-and-stair-validation.md), [04 §1.5, §3.3](./04-2d-floorplan-ui-and-test-plan.md) | 1 API キー複数モデル登録 ＋ レビューモデル選択ダイアログ ＋ 階切替ボタン ＋ 手動レビュー Blueprint 化 ＋ リッチ ASCII / `must_haves` 充足表 ＋ 差分プレビュー要約・前後切替 ＋ 選択要素連携・却下理由チップ |
| **Slice B** | `app/slice-b-stairs-fixtures-circulation`<br>`hap-model`, `hap-geometry`, `hap-storage`, `hap-estimator`, `hap-validator`, `hap-engine`, `hap-ai`, `hap-app-api`, `frontend` | [02](./02-stair-model-and-geometry-engine.md), [03 §1〜4](./03-static-circulation-and-stair-validation.md), [04](./04-2d-floorplan-ui-and-test-plan.md) | `SCHEMA_VERSION=3`（v1/v2透過互換）＋ 階段/開口/設備/家具目安/下階透かし/寸法線 ＋ 全館・生活動線・法規 ＋ 診断平易化＆「AI に修正依頼」ボタン ＋ Stage 1 矛盾解消・Rust 自動補正 ＋ 決定論/実測 Evals 非劣化確認 |
| **Slice C** | `app/slice-c-vlm-review-and-evals`<br>`hap-geometry`, `hap-ai`, `hap-app-api`, `frontend` | [03 §4.3〜4.4](./03-static-circulation-and-stair-validation.md) | Rust 簡易 PNG 生成＋マルチモーダル VLM レビュー（非対応プロバイダフォールバック）。※ Best-of-N は Slice B 実測 Evals で初手局所解の課題が確認された場合のみ任意（既定 OFF）モードとして導入 |
| **Slice D** | `app/slice-d-ai-web-search`<br>`hap-ai`, `hap-app-api`, `frontend` | [05](./05-ai-web-search-and-browser-design.md) | ネイティブ検索 / BYOK 検索 / `web_fetch` SSRF・インジェクション隔離テスト ＋ `AiActivityItem` / 引用 UI 確認 |

※ 先行設計 [005_plan-milestone1-5-ai-floorplan-quality](../005_plan-milestone1-5-ai-floorplan-quality/02-validator-profiles-and-plan-rules.md) §3.2 の「`Stair` スキーマ不変」は `AGENTS.md` §1 の新番号優先ルールに従い、本設計 `006_` で正式拡張する。

### 計画上の意図的な不採用・条件付き採用（過剰設計・スコープ膨張の回避）
- **常時デフォルトの Best-of-N（毎回 2〜3 案並列生成）は不採用**: BYOK 運用で API コストと待ち時間が 2〜3 倍になるため既定は 1 案生成を維持する。Slice B 後の実測 Evals で初手局所解による頭打ちが定量確認された場合のみ、Slice C で任意 ON の「じっくり 2 案比較生成」モードとして導入する。
- **別スキーマ「要件台帳」＋履歴自動要約 LLM 圧縮は不採用**: `DesignBrief`（`must_haves` / `avoid_list` / `tradeoff_summary`）および `CirculationPreferences.lifestyle_goals` との状態二重管理・毎ターン追加コストを避けるため新設せず、既存 `DesignBrief.must_haves` の上限緩和（12→20 件）とヒアリング時の確実な反映で代替する。
- **Stage 2 / Stage 3 ごとのモデル・思考深度マトリクス設定は不採用**: 設定画面のシンプル化（`06`）に逆行するため、「作成モデル（チャット選択）＋レビューモデル（レビュー時選択）」の 2 軸に絞る。
- **アプリ UI からの失敗案 Eval エクスポートは不採用**: 施主向け UI へ開発者専用機能を混在させず、既存 `.hap-savefile` / AI トレースから開発側でフィクスチャ化する。
- **プロジェクト内の案 A / B / C 並列分岐管理は本計画対象外**: `.hap-savefile`・Undo/Redo・ロック・セッション紐付けへ波及する独立大型機能のため、単一案の品質向上を優先し将来 Milestone へ分離する。
- **参考図面・手描きスケッチ画像からのゾーニング生成は Slice C 後続へ分離**: まず Slice C の VLM レビューで `LlmRequest.image_attachments` 基盤を安定させた後、独立 PR として検討する。

---

## 4. スキーマ互換方針（`SCHEMA_VERSION: 2 → 3`）

| 対象型 | 追加フィールド | Serde 属性 | 互換性保証 |
| :--- | :--- | :--- | :--- |
| `Stair` | `entry_side`, `exit_side`, `turn_direction`, `corner_style` | `#[serde(default, ...)]` | v1/v2 ファイルは `None / Default` で透過読込 |
| `Floor` | `fixtures: Vec<Fixture>` | `#[serde(default, skip_serializing_if = "Vec::is_empty")]` | v1/v2 ファイルは空配列で透過読込 |
| `LockSet` | `locked_fixtures: BTreeSet<FixtureId>` | `#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]` | v1/v2 ファイルは空集合で透過読込 |
| `ProjectDocument` | `circulation_preferences: CirculationPreferences`, `last_compiled_blueprint: Option<StoredBlueprintSnapshot>` | `#[serde(default, skip_serializing_if = ...)]` | v1/v2 ファイルは既定値/`None` で透過読込 |
| `AiSettings` | `web_search: WebSearchSettings`（Phase 5：`ai-settings.json`） | `#[serde(default)]` | 旧設定ファイルは既定値で透過読込 |

- 既存 `crates/hap-storage/src/lib.rs` の `migrate_project_json`（実装済み）を `1 | 2 =>` で `SCHEMA_VERSION = 3` へ昇格する最小拡張のみ行う。

---

## 5. アーキテクチャ不変条件チェック（`design-doc-check`）

| 不変条件（[AGENTS.md](../../AGENTS.md) §4） | 適合 | 根拠箇所 |
| :--- | :---: | :--- |
| **1. Rust Core 集約** | 適合 | `Stair`/`Fixture`/`CirculationPreferences`/`StoredBlueprintSnapshot` モデル、5種階段ジオメトリ、設備カタログ＆家具目安自動配置、開口分類、全館動線・生活動線・法規5ルール検証、階段/バルコニー面積算入、既存 `reviewer.rs` 連携＋Rust 側簡易平面図 PNG 生成、Web 検索・HTML 抽出・SSRF 防御すべてを Rust クレートへ集約（[02](./02-stair-model-and-geometry-engine.md), [03](./03-static-circulation-and-stair-validation.md), [05](./05-ai-web-search-and-browser-design.md)）。 |
| **2. 薄い Tauri UI（将来 GPUI 載せ替え）** | 適合 | UI は ViewModel DTO の SVG 描画と `PatchBatch` / `UiCommand` 送信のみ。Web 検索・レビューモデル検証も Rust Core 側で完結させ、Tauri 層へ業務ロジックを漏らさない（[04](./04-2d-floorplan-ui-and-test-plan.md), [05 §2](./05-ai-web-search-and-browser-design.md), [06 §4](./06-ai-model-settings-and-review-dialog.md)）。 |
| **3. 3D ビューワー別プロセス分離** | 適合 | `Stair` の向き・コーナー種別および `Fixture` の種別・バリアント・3D 寸法が `live-scene.json` へそのまま出力され、Milestone 2 の Godot 3D モデリングへ無破壊連携する（[02 §3.4](./02-stair-model-and-geometry-engine.md)）。 |
| **4. プラグイン境界** | 適合 | `ProjectDocument` 単一モデル構造および `plugin_extensions` 名前空間境界を変更しない。 |
| **5. アプリ内 AI 安全装置** | 適合 | AI の間取り・設備・動線目標変更はすべて Rust 検証・ロック保護・差分プレビュー・人間承認を通過。Web 取得テキストは Untrusted Data として隔離し、インジェクションによるロック解除や無断上書きを禁止する（[03](./03-static-circulation-and-stair-validation.md), [05 §4](./05-ai-web-search-and-browser-design.md)）。 |
