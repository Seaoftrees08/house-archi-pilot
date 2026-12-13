# 01. Milestone 1 抜け漏れ監査とブラッシュアップロードマップ（Phase 14〜17）

本書は、既に完了・マージ済みの **Milestone 1（Core）Rust 基盤（`001_plan-core-design`: Phase 0〜8）** および **BYOK・Tauri GUI・2D キャンバス（`002_plan-milestone1-gui-and-byok`: Phase 9〜13）** の実装結果を [企画草案 (docs/draft.md)](../../docs/draft.md) と突合し、Milestone 2 へ進む前に解消すべき抜け漏れ・UI 乖離・リファクタリング対象（**Phase 14〜17**）を定義する。

全体アーキテクチャおよび 5 つの不変条件は [Core 基本設計書](../core-architecture.md)、AI 安全方針は [アプリ内AI組み込み設計方針](../in-app-ai-architecture.md) を正本とする。

---

## 1. Milestone 1 抜け漏れ監査マトリクス（現状 vs 要件）

| 領域 | 企画草案（Milestone 1 / §2 UI方針）の要件 | 現状の実装（事実） | 判定 | 対応 Phase |
| :--- | :--- | :--- | :---: | :---: |
| **初期プロジェクト** | 起動・新規作成後すぐに 1F 間取りを描画可能 | `hap_model::fixtures::empty_project` が `floors: vec![]` のため、上部 `階:` プルダウンが空になりキャンバスが入力を無視する | ✕ バグ | Phase 14 |
| **階管理** | 1F/2F 等の追加・削除・切替、階高・天井高・FL 設定 | 階切替プルダウンのみ。階の追加/削除 UI および階高・基準天井高の編集 UI がない | ✕ 未実装 | Phase 14, 15 |
| **2D ビューポート** | 敷地全体が見渡せる初期表示、ズーム倍率表示、全体表示（Fit） | `INITIAL_VIEWPORT` が原点寄り固定で敷地左下隅しか見えない。ズーム倍率表示や Fit ボタンがない | △ 不足 | Phase 14 |
| **2D 基本編集** | 部屋・壁・柱・建具・**階段**の配置、移動、**リサイズ、削除** | 階段配置なし、要素削除（`Delete` 等）なし、部屋/壁のリサイズなし、建具種別（片開き/引き戸/窓等）の選択 UI なし | △ 不足 | Phase 14, 16 |
| **部屋と壁の連携** | 3D ホームデザイナー風の直感的な部屋配置・建具吸着 | 部屋矩形と壁が完全に別操作（部屋を描いても外周壁が生成されない） | △ 不足 | Phase 16 |
| **作図支援** | SketchUp 風のリアルタイム寸法表示・標準ショートカット | `Esc` 以外のショートカット（`Ctrl+Z/Y/S`, `Delete`）なし、描画/リサイズ中の寸法表示なし | ✕ 未実装 | Phase 14, 16 |
| **敷地・配置条件** | 土地形状、方位、道路付け、建ぺい率/容積率/高さ制限 | `SiteConfigTab` は方位・建ぺい率・容積率・高さ制限のみ。土地サイズ/頂点・接道辺・建物オフセット編集がない | △ 不足 | Phase 16 |
| **立体・構造基礎データ** | 天井高、階高、屋根形状・勾配・軒の出・棟高、工法 | 屋根形状・勾配のみ編集可。工法・モジュール・軒の出・棟高・階高/天井高の編集 UI がない | △ 不足 | Phase 14, 16 |
| **Properties パネル** | UE/VS 風に全選択要素の詳細を数値入力・編集、ロック切替 | 部屋/壁/建具の一部項目のみ編集可。柱・階段・階・敷地・屋根は生 JSON (`<pre>`) 表示 | △ 不足 | Phase 16 |
| **全体レイアウト** | VS Code ベース（アイコン ActivityBar＋左サイドバー＋開閉/リサイズ） | 文字ボタン ActivityBar（中央/右タブと機能が重複）、左プライマリサイドバーなし、ペインのリサイズ/開閉不可 | △ 乖離 | Phase 15 |
| **AI 間取り生成エンジン（`hap-ai`）** | 自然言語の要件ヒアリング・間取り生成・連続修正提案 | `system_instruction` が 1 行のみ、`patches.items` が `{"type": "object"}` のみ（`GeminiProvider` は `tools` 未設定）で実 LLM が 100% パースエラーになる。JSON パース失敗時リトライなし、`FloorplanSummary` の壁座標・建具・柱・階段・`module_grid`/`roof` 欠落、会話履歴・ヒアリング非対応 | ✕ 致命的 | Phase 17 |
| **AI チャット UI** | VS Code / Antigravity 風のモダン AI チャット＋差分承認 | `AiChatPanel` は単発プロンプト入力＋ステータス表示のみで、会話履歴スレッドがない | △ 不足 | Phase 17 |
| **リアルタイム概算** | 床面積・坪数・概算金額のリアルタイム表示 | `StatusBar` に `ViewModel.estimate.summary` 経由で表示済み | ○ 済 | 維持 |

---

## 2. Phase 14〜17 依存関係（DAG）と対象スコープ

```mermaid
flowchart TD
    P13["Phase 9-13: BYOK・Tauri GUI・2Dキャンバス基盤 (完了済み)"]
    P14["Phase 14: 初期1F生成・ViewModel拡張・階管理・削除・Fit・ショートカット"]
    P15["Phase 15: VS Codeベースレイアウト刷新（アイコンActivityBar・LeftSidebar・リサイズ）"]
    P16["Phase 16: 2D作図UX強化（階段・壁同時生成・リサイズ・寸法）＆ Properties/敷地拡充"]
    P17["Phase 17: hap-ai改修・AIチャットUI・Layer 8拡充・自動/手動検証網羅"]

    P13 --> P14
    P14 --> P15
    P14 --> P16
    P15 --> P16
    P16 --> P17
```

| Phase | 主な対象 | 詳細設計書 | 完了ゲート |
| :--- | :--- | :--- | :--- |
| **Phase 14** | `hap-model` (`starter_project`), `hap-app-api` (`ViewModel` 拡張), `frontend/` (`coords.ts`, `patchBuilder.ts`, ショートカット, `[+階追加]`) | [02. 初期1F生成と ViewModel 拡張](./02-core-starter-and-viewmodel-ext.md) | `cargo test --workspace` / `npm --prefix frontend run test` |
| **Phase 15** | `frontend/` (`ActivityBar` アイコン化, `LeftSidebar` 新設, 右/下ペイン開閉・ドラッグリサイズ) | [03. VS Code 風レイアウトと 2D 作図 UX](./03-vscode-layout-and-2d-ux.md) | `npm --prefix frontend run lint && typecheck && test` |
| **Phase 16** | `frontend/` (`FloorplanCanvas` 階段/壁同時生成/リサイズ/寸法表示, `PropertiesPanel` 全要素フォーム化, `SiteConfigTab` 拡充) | [03. VS Code 風レイアウトと 2D 作図 UX](./03-vscode-layout-and-2d-ux.md) | `npm --prefix frontend run test && build` |
| **Phase 17** | `crates/hap-ai`（`PatchOp` スキーマ・`system_instruction`・JSON パース失敗リトライ・`FloorplanSummary` 拡充・マルチターン対話/ヒアリング）、`frontend/`（`AiChatPanel` スレッド UI・`FloorplanCanvas` Layer 8 建具/複数階プレビュー）＋ 全自動/実 LLM・モック統合・手動受入テスト | [04. AI 間取り生成エンジン・チャット UI と検証計画](./04-ai-chat-and-verification-plan.md) | 全 Rust/Frontend CI ゲート ＋ 手動受入 `M-01`〜`M-17` |

---

## 3. Open Questions（未確定事項・人間判断待ち）

実装フェーズ（`app/*`）へ入る前に、以下の 3 点について人間側の判断を仰ぐ。

1. **部屋描画時の外周壁同時生成のデフォルト設定**:
   - 部屋矩形をドラッグ配置した際、デフォルトで「外周 4 辺の壁も同時生成する（左パレットのチェックボックスで ON/OFF 切替可能）」動作にしてよいか？
2. **AI チャット履歴の保存範囲**:
   - 会話履歴スレッド（ユーザー指示・AI 提案理由・承認/却下結果）は、まず **アプリ起動中のセッション内メモリ保持**（`.hap-savefile` には保存しない）としてよいか？
3. **実装 PR の分割単位**:
   - Phase 14〜17 を 1 つの `app/milestone1-brushup` ブランチ（フェーズごとに細かく commit）で 1 PR にまとめるか、Phase 14（バグ修正・基本操作補完）と Phase 15〜17（UI 刷新・拡充）の 2 PR に分けるか？

---

## 4. アーキテクチャ不変条件（`design-doc-check`）適合性検証

| 不変条件（[AGENTS.md](../../AGENTS.md) §4） | 適合 | 根拠・設計上の担保箇所 |
| :--- | :---: | :--- |
| **1. Rust Core 集約** | ○ 適合 | `starter_project`、面積・坪数・概算計算、整合性チェック、ロック継承解決、Undo/Redo、BYOK AI 通信はすべて Rust Core（`hap-model` / `hap-engine` / `hap-app-api` 等）に維持。UI 側で計算・判定を新設しない（[02 §4](./02-core-starter-and-viewmodel-ext.md)）。 |
| **2. 薄い Tauri UI（将来 GPUI 移行）** | ○ 適合 | `LeftSidebar` や `PropertiesPanel`、`FloorplanCanvas` は `ViewModel` の表示と `UiCommand` / `PatchBatch` 発行のみに徹する。一時表示状態（ズーム、ペイン幅、チャット表示履歴）のみ `uiStore` に閉じる（[03 §1](./03-vscode-layout-and-2d-ux.md)）。 |
| **3. 3D ビューワー別プロセス分離** | ○ 適合 | 変更対象は Core の `starter_project` / `ViewModel` と 2D GUI のみであり、`live_scene_dir` への自動保存・別プロセス連携境界を変更しない。 |
| **4. プラグイン境界** | ○ 適合 | `PluginExtension` および単一データモデル境界には一切手を加えない。 |
| **5. アプリ内 AI 安全装置** | ○ 適合 | `hap-ai` の `PatchOp` スキーマ厳格化・JSON パース失敗リトライも `DEFAULT_MAX_RETRIES = 2` 上限内に収め、パッチを伴わない要件ヒアリング応答時はモデル変更を行わない。設計変更時は引き続き Rust 側の検証ループ・楽観ロック（`expected_base_revision`）・ロック保護・人間承認必須フローを通る（[04 §1〜2](./04-ai-chat-and-verification-plan.md)）。 |
