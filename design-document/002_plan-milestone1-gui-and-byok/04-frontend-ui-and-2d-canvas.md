# 04. フロントエンド UI と 2D 間取りキャンバス設計（Phase 12〜13 対象）

本書は、Tauri v2 WebView 上で動作するフロントエンド（`frontend/`）の画面構成・状態管理・2D インタラクティブ間取りキャンバス・AI 差分プレビュー・BYOK 設定 UI の詳細仕様を定める。

UI 設計方針の正本は [企画草案 (docs/draft.md)](../../docs/draft.md) §2「UI / UX 設計方針」および §3「将来的なUI刷新を見据えた分離設計」とする。

---

## 1. 技術選定と薄い UI 原則

### 1.1 スタック選定
- **フレームワーク**: React 19 + TypeScript（`strict: true`）+ Vite 6
- **軽量ローカル UI 状態**: Zustand（選択ツール・ズーム倍率・パンオフセット・サイドバー開閉など**一時的な表示状態のみ**を保持。建築モデルの正本は保持しない）
- **描画**: **SVG（Scalable Vector Graphics）** による 2D ベクターキャンバス（100室未満の住宅規模では DOM クリック判定・ホバー・CSS ハイライト・シャープな文字/寸法線描画が最も堅牢で開発・テスト効率が高い）
- **テスト・品質**: ESLint + `tsc --noEmit` + Vitest + `@testing-library/react`

### 1.2 ディレクトリ構成
```text
frontend/
├── package.json            # lint / typecheck / test / build スクリプト定義（CI連携）
├── tsconfig.json
├── vite.config.ts
└── src/
    ├── api/
    │   ├── types.ts        # hap-app-api ViewModel / UiCommand / DomainEvent 対応型
    │   └── client.ts       # Tauri invoke/listen ラッパー＋テスト用インメモリモック
    ├── store/
    │   └── uiStore.ts      # 表示状態専用（activeTool, zoom, panMm, rightSidebarTab, settingsOpen）
    ├── layout/
    │   ├── ActivityBar.tsx
    │   ├── TopToolbar.tsx
    │   ├── RightSidebar.tsx
    │   ├── BottomPanel.tsx
    │   └── StatusBar.tsx
    ├── canvas/
    │   ├── coords.ts       # mm <-> screen 座標変換（純粋関数）
    │   ├── patchBuilder.ts # ユーザー操作 -> PatchBatch 変換（計算ロジック禁止）
    │   └── FloorplanCanvas.tsx
    └── panels/
        ├── PropertiesPanel.tsx
        ├── AiChatPanel.tsx
        ├── AiDiffPreviewCard.tsx
        ├── DiagnosticsPanel.tsx
        ├── SiteConfigTab.tsx
        └── AiSettingsModal.tsx
```

---

## 2. VS Code ベース全体レイアウト（Phase 12）

[docs/draft.md](../../docs/draft.md) §2 の「全体レイアウト（VS Code ベース）」に完全準拠する。

```text
+-----------------------------------------------------------------------+
| TopToolbar: [新規] [開く] [保存*] | [Undo] [Redo] | [1F/2F切替] [Grid] |
+----+-------------------------------------------+----------------------+
| A  | MainEditorArea (タブ切替)                 | RightSidebar         |
| c  | [2D間取り図] [敷地・配置条件]             | [AI Chat | Properties]|
| t  |                                           |                      |
| B  |                                           | (AIプロンプト/差分承認|
| a  |          2D SVG Canvas / Site Form        |  or 選択要素編集・   |
| r  |                                           |  ロックトグル)       |
|    +-------------------------------------------+                      |
|    | BottomPanel: [診断・警告一覧 (N件)] [AIトレース]                  |
+----+-------------------------------------------+----------------------+
| StatusBar: 延床: 99.37m2 (30.06坪) | 概算: 22,545,000円 | Standard    |
+-----------------------------------------------------------------------+
```

### 各領域の責務
1. **左アクティビティバー (`ActivityBar`)**:
   - 作業モード切替：`間取り作成`、`敷地・法規制`、`AIアシスタント`、`BYOK設定`（モーダル起動）、`計算実行（Milestone 3 予約トリガー枠：`TriggerHeavyCalculation`）`。
2. **上部ツールバー (`TopToolbar`)**:
   - ファイル操作（`NewProject`, `pick_open_file` → `OpenProject`, `pick_save_file` → `SaveProject`）、`Undo` / `Redo`（`can_undo` / `can_redo` に連動して disabled 制御）、階セレクタ、グリッドスナップ ON/OFF。
3. **右側セカンダリーサイドバー (`RightSidebar`)**:
   - **Properties タブ**: `ViewModel.properties.selected_properties` を表示。部屋名・壁厚・壁高・耐力壁フラグ・建具幅/高さ/下端高・勝手などの数値入力、および **ロック（AI変更禁止）トグルボタン**（`SetLock`）を配置。ロック中または階ロック継承時は編集中止アイコンを表示。
   - **AI Chat タブ**: 自然言語プロンプト入力、`submit_ai_prompt` 実行中の状態表示、`WAITING_FOR_APPROVAL` 停止時の **差分プレビューカード（`AiDiffPreviewCard`）** と **[承認して適用] / [却下]** ボタン、エスカレーション時の診断理由表示。
4. **下部パネル (`BottomPanel`)**:
   - **[診断・警告一覧] タブ**: `ViewModel.diagnostics.report.diagnostics` を `Error`（赤）/ `Warning`（黄）で一覧表示。項目クリックで `floor_id` へ階を切り替え、`location`（`Point2`）を中心にキャンバスをパン＆対象要素を点滅ハイライトする。
   - **[AIトレース] タブ**: `ViewModel.last_ai_trace`（Core 側でサニタイズ済みの状態遷移・リトライ履歴・エラー理由）を Read-Only 表示する。
5. **下部ステータスバー (`StatusBar`)**:
   - `ViewModel.estimate.summary` から `total_floor_area_m2`・`tsubo`・`estimated_price_jpy`・工法/グレード、および `is_dirty`（未保存 `*`）を表示する（フロント側での再計算は行わない）。

---

## 3. 2D インタラクティブ間取りキャンバス設計（Phase 13）

### 3.1 座標変換（右手系 mm ↔ スクリーン px）
Core の正本は右手系（`+X` 東、`+Y` 北、単位 `Mm(i64)`）である一方、SVG スクリーン座標は `+Y` 下方向となるため、変換関数 `canvas/coords.ts` で一貫して変換する。

- `mmToScreen(p: Point2, viewport: Viewport): { sx: number; sy: number }`:
  - `sx = (p.x - viewport.centerMm.x) * viewport.pxPerMm + viewport.widthPx / 2`
  - `sy = (viewport.centerMm.y - p.y) * viewport.pxPerMm + viewport.heightPx / 2`（**Y 軸反転**）
- `screenToMm(sx: number, sy: number, viewport: Viewport): Point2`:
  - `x = Math.round((sx - viewport.widthPx / 2) / viewport.pxPerMm + viewport.centerMm.x)`
  - `y = Math.round(viewport.centerMm.y - (sy - viewport.heightPx / 2) / viewport.pxPerMm)`

### 3.2 SVG レイヤー構成（下層から上層順）
1. **背景グリッド層**: `ModuleGrid`（910mm 尺 / 1000mm メーター / Custom）に応じた主線・補助線。
2. **敷地・方位層**: 敷地境界ポリゴン（破線）、接道辺ハイライト、真北方位コンパス（`north_azimuth_deg` 回転）。
3. **部屋層**: 壁芯基準の `Room.polygon` 半透明塗り＋部屋名・面積表示（`is_void` 吹抜は斜線ハッチング）。
4. **階段層**: `Stair.footprint` 矩形/多角形と段板線。
5. **壁・柱層**: 壁線分（`thickness_mm` に比例した太さ、`is_load_bearing` 耐力壁は濃色）、通し柱（二重四角）/ 管柱（四角）。
6. **建具層**: 壁上の窓線・開き戸の 90° 円弧扇形・引き戸スライド矢印（`OpeningViewDto` の位置・勝手・開き方向をそのまま描画）。
7. **ロック・選択オーバーレイ層**: 選択要素の端点ハンドル、ロック中要素（`is_locked == true`）の南京錠バッジ。
8. **AI 差分プレビュー層**: `ViewModel.pending_ai_diff` が存在する間のみ描画：
   - **追加 (`Add*`)**: 緑色破線・半透明ハイライト
   - **変更/移動 (`Update*`)**: 青色ハイライト＋旧位置→新位置の矢印
   - **削除 (`Remove*`)**: 赤色取り消し破線ハイライト

### 3.3 編集操作と `PatchBatch` 発行ルール
- **ツール種別 (`activeTool`)**: `Select`（選択・移動）/ `DrawRoom`（矩形・頂点配置）/ `DrawWall`（2点クリック壁配置）/ `PlaceOpening`（壁上クリックでドア・窓配置）/ `PlaceColumn`
- **ドラッグ中の挙動**: マウス移動中は `uiStore` 内の仮ゴースト座標のみ更新し、IPC を乱発しない。
- **確定時**: マウスアップ／配置確定時に、`patchBuilder.ts` が単一の `PatchBatch`（`source: "human"`, `idempotency_key: crypto.randomUUID()`）を生成して `dispatch_command(ApplyHumanPatch)` を 1 回だけ送信する。
- **AI 承認中の競合防止**: `pending_ai_diff` 表示中は `ApproveAiProposal` に `pending_ai_diff.base_revision` を渡す。もしユーザーが先に手動編集して `revision` が進んだ場合、Rust Core が `RevisionConflict` を返すため、UI は「モデルが更新されたため AI 提案を再生成してください」とトースト/チャット表示し、古いパッチを強制反映させない。

---

## 4. 「薄い UI」禁止事項チェックリスト

将来 **Rust GPUI** へ UI 層のみを載せ替えるため、フロントエンド（TypeScript）には以下を**実装してはならない**。

- [ ] 床面積・坪数・概算金額の算出（必ず `ViewModel.estimate` を表示）
- [ ] 建ぺい率・容積率・斜線制限の合否判定（必ず `ViewModel.diagnostics` を表示）
- [ ] 部屋閉合・自己交差・ドア軌跡干渉・上下階壁ズレの判定
- [ ] 階/部屋/壁ロックの継承解決（必ず Core から受け取る `is_locked` フラグを参照）
- [ ] `PatchOp` の直接モデルマージや Undo/Redo 履歴のフロントエンド保持
- [ ] フロントエンドから外部 LLM API（`https://api.openai.com` 等）や OS ファイルシステムへの直接アクセス

---

## 5. Phase 12〜13 テストケース一覧

| ID | 対象 Phase | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-F01` | Phase 12 | UI 状態機械 | `pending_ai_diff` があるときのみ承認/却下 UI が表示され、承認クリックで `ApproveAiProposal`（`expected_base_revision` 一致）が 1 回だけ呼ばれること |
| `T-F02` | Phase 12 | ロック表示 | `selected_properties.is_effectively_locked == true` のとき編集入力が disabled となり、`SetLock` トグルで解除コマンドが送出されること |
| `T-F03` | Phase 12 | BYOK 隔離 | API キー設定モーダルで `store_api_key` 送信後、画面状態・`ViewModel` に API キー平文が保持されないこと |
| `T-F04` | Phase 13 | 座標変換 | `mmToScreen` と `screenToMm` がズーム・パン条件下で往復一致し、+Y 北向きが画面上方向へ反転すること |
| `T-F05` | Phase 13 | パッチ生成 | 2点壁作成・部屋移動確定操作がフロント側で独自計算せず `ApplyHumanPatch` 1 バッチのみを発行すること |
| `T-F06` | Phase 13 | 診断ジャンプ | 下部診断パネルのアイテムクリックで該当階へ切り替わり、`viewport.centerMm` が診断 `location` へ移動すること |
