# 03. VS Code 風レイアウトと 2D 作図 UX 設計（Phase 15〜16 対象）

本書は、[企画草案 (docs/draft.md)](../../docs/draft.md) §2「UI / UX 設計方針」（採用優先順位：`VS Code` ＞ `SketchUp` / `3D ホームデザイナー` ＞ `Unreal Engine` / `Visual Studio`）に沿って、フロントエンドの全体レイアウト・2D キャンバス操作感・Properties・敷地タブを刷新するための詳細仕様を定める。

---

## 1. UI 設計方針マッピング

| 参考ツール | 採り入れる操作体系・見た目 | 対象コンポーネント |
| :--- | :--- | :--- |
| **VS Code** | 左アイコン ActivityBar ＋ 左プライマリサイドバー（Explorer/Parts）＋ タブ付きメインエディタ ＋ 右セカンダリーサイドバー ＋ 下部パネル ＋ ステータスバー ＋ ペイン開閉/リサイズ | `ActivityBar.tsx`, `LeftSidebar.tsx` [NEW], `RightSidebar.tsx`, `BottomPanel.tsx`, `TopToolbar.tsx`, `App.tsx`, `app.css` |
| **SketchUp** | 2D モデリング中のリアルタイム寸法表示（長さ / 幅×奥行）、直感的な押し引き・リサイズハンドル、全体表示（Zoom Extents / Fit） | `FloorplanCanvas.tsx`, `coords.ts` |
| **3D ホームデザイナー** | 左パレットから部屋用途（LDK/和室/水回り等）・壁・建具（ドア/引き戸/窓）・柱・階段を選んで配置、部屋描画時の外周壁同時生成、壁への建具スナップ | `LeftSidebar.tsx` [NEW], `FloorplanCanvas.tsx`, `patchBuilder.ts` |
| **Unreal Engine / Visual Studio** | インスペクタのカテゴリ折りたたみセクション、全選択要素（建物全体/階/部屋/壁/建具/柱/階段）の数値入力・編集、生 JSON 表示の全廃 | `PropertiesPanel.tsx`, `SiteConfigTab.tsx` |

---

## 2. VS Code ベース全体レイアウト（Phase 15）

```text
+-----------------------------------------------------------------------------------+
| TopToolbar: [Project*] [新規] [開く] [保存*] | [Undo] [Redo] | [階▼][+階] [Grid] |
+----+------------------+----------------------------------+------------------------+
| A  | LeftSidebar      | MainEditorArea (タブ切替)        | RightSidebar           |
| c  | [階層 | パーツ]  | [2D間取り図] [敷地・配置条件]    | [AI Chat | Properties] |
| t  | (折りたたみ・    |                                  | (折りたたみ・          |
| B  |  幅リサイズ可)   |   2D SVG Canvas / Site Form      |  幅リサイズ可)         |
| a  |                  |   + 右下 Zoom/Fit コントロール   |                        |
| r  |                  +----------------------------------+                        |
|    |                  | BottomPanel (開閉・高さリサイズ) |                        |
|    |                  | [診断・警告一覧] [AIトレース]    |                        |
+----+------------------+----------------------------------+------------------------+
| StatusBar: 延床: 99.37m² (30.06坪) | 概算: 22,545,000円 | 尺モジュール | rev.N   |
+-----------------------------------------------------------------------------------+
```

### 2.1 `ActivityBar`（アイコン化＋責務統一）
従来の文字ボタン（中央タブ・右タブと重複）を廃止し、**SVG アイコン＋ツールチップ**に統一する。
- **上部グループ（プライマリビュー切替）**:
  - `モデル階層`（Explorer アイコン）：`LeftSidebar` を `outline` モードで開く（同じアイコン再クリックで折りたたみ）。
  - `作図パーツ`（Shapes アイコン）：`LeftSidebar` を `palette` モードで開く（同じアイコン再クリックで折りたたみ）。
  - `敷地・配置条件`（Map/Site アイコン）：中央メインタブを `site` へフォーカス。
- **下部グループ（ユーティリティ）**:
  - `計算実行`（Calculator アイコン）：`TriggerHeavyCalculation`（Milestone 3 予約枠）。
  - `BYOK 設定`（Gear アイコン）：`AiSettingsModal` を開く。

### 2.2 `LeftSidebar`（新規：`frontend/src/layout/LeftSidebar.tsx`）
1. **モデル階層（`outline` モード）**:
   - プロジェクト名ヘッダ＋`[+階追加]` ボタン
   - `敷地 (Site)` / `屋根 (Roof)`（クリックで `SelectElement` + ロック状態表示）
   - 各階（`1F`, `2F`...）：クリックで階切替＆選択、階ロックアイコン、階削除ボタン（`window.confirm` 付き）
   - アクティブ階配下の要素ツリー：`部屋` / `壁` / `柱` / `建具` / `階段`（クリックで `SelectElement` 発行＆キャンバスハイライト）
2. **作図パーツパレット（`palette` モード）**:
   - 基本ツール：`選択 (Select)`
   - **部屋プリセット**：`LDK` / `洋室` / `和室` / `玄関` / `浴室` / `洗面` / `トイレ` / `廊下` / `収納` / `吹抜`（選択すると `draw_room` ツールが有効化され、プリセットの `name` / `kind` / `is_void` を適用）。
     - トグル：`☑ 外周壁を同時作成`（デフォルト ON）
   - **壁プリセット**：`外壁 (exterior)` / `間仕切壁 (interior_partition)` / `耐力壁 (is_load_bearing: true)`
   - **建具プリセット**：`片開きドア` / `両開きドア` / `引き戸` / `引違い窓` / `FIX窓`
   - **柱プリセット**：`管柱 (post)` / `通し柱 (through)`
   - **階段プリセット**：`直階段 (straight)` / `L字階段 (l_shaped)` / `折り返し階段 (u_shaped)`
     - トグル：`☑ 到達階に吹抜（is_void: true）を同時作成`（デフォルト ON。2F 以上存在時に `STRUCT-003` を配置直後から満たすため）

### 2.3 ペイン開閉・ドラッグリサイズ（`uiStore.ts`）
`uiStore` に以下の一時 UI 状態を追加する（正本モデルとは無関係）：
- `leftSidebarOpen: boolean`, `leftSidebarTab: "outline" | "palette"`, `leftSidebarWidthPx: number`（既定 240、範囲 180〜420）
- `rightSidebarOpen: boolean`, `rightSidebarWidthPx: number`（既定 320、範囲 240〜520）
- `bottomPanelOpen: boolean`, `bottomPanelHeightPx: number`（既定 170、範囲 90〜380）
- パーツ配置用プリセット状態（`roomPreset`, `includeWallsOnRoomDraw`, `wallPreset`, `openingPreset`, `columnPreset`, `stairPreset`）

---

## 3. 2D キャンバス UX 仕様（Phase 14 & 16）

### 3.1 初期敷地オートフィット＆ズームコントロール
- `coords.ts` に `computeFitViewport(boundary: Point2[], widthPx: number, heightPx: number, paddingPx = 48): Partial<ViewportState>` を追加。
- プロジェクト初期読込時・`NewProject` / `OpenProject` 完了時（`site.boundary` 変化時）に自動フィットし、敷地全体（破線＋接道オレンジ線）がキャンバス中央に収まるようにする。
- キャンバス右下にフローティングバーを配置：`[-]` / `{Math.round(viewport.pxPerMm * 1000)}px/m`（または倍率表示）/ `[+]` / `[全体表示]`。

### 3.2 キーボードショートカット（`App.tsx`）
`input` / `textarea` / `select` にフォーカスがある場合は発火させない：
- `Ctrl+Z`（macOS `Cmd+Z`）：`Undo`
- `Ctrl+Y` / `Ctrl+Shift+Z`（macOS `Cmd+Shift+Z`）：`Redo`
- `Ctrl+S`（macOS `Cmd+S`）：`SaveProject`
- `Delete` / `Backspace`：選択中の要素（`room` / `wall` / `column` / `opening` / `stair`、かつ `!is_effectively_locked`）を削除
- `Escape`：進行中ドラッグのキャンセル、`select` ツールへ戻す

### 3.3 作図・編集操作の拡充（`FloorplanCanvas.tsx`）
1. **階段配置ツール (`place_stair`)**:
   - **単階時の `STRUCT-003` ブロック対策**: `hap-validator` は `stair.from_floor == stair.to_floor` を `STRUCT-003`（`Severity::Error`）として検出し、AI 側の `ValidationMode::Strict` 検証を全面ブロックする。そのため階が 1 つしかない状態で階段ツールを選択または配置しようとした場合は、無警告での仮配置（`to_floor: floorId`）を行わず、「2F が未作成のため `STRUCT-003` エラーが発生し AI 提案がブロックされます。先に `[+階追加]` で 2F を作成してください」というガイドバナーを表示し、2F 追加後に Properties の `to_floor` を設定する導線を明示する。
   - **2F 以上存在時の吹抜同時生成**: ドラッグ矩形で階段フットプリントを配置し、接続先階 `to_floor` は次の上階を自動選択する。左パレットの `☑ 到達階に吹抜（is_void: true）を同時作成` が ON の場合は、同一 `PatchBatch` 内で `add_stair` ＋ 到達階への `add_room`（`is_void: true`、階段フットプリントと同一ポリゴン）を発行し、配置直後から `STRUCT-003` を満たす。
2. **部屋 4 角リサイズハンドル**: `select` ツールで部屋を選択中（かつ `!is_effectively_locked`）のとき、4 角（または矩形バウンディング 4 角）にハンドルを表示。ドラッグでグリッドスナップ付きリサイズし、確定時に単一 `UpdateRoom` を発行。
3. **壁端点ハンドル**: `select` ツールで壁を選択中（かつ `!is_effectively_locked`）のとき、始点・終点ハンドルを表示。ドラッグで伸縮・角度調整し、確定時に単一 `UpdateWall` を発行。
4. **リアルタイム寸法表示（SketchUp 風）**:
   - 部屋描画／リサイズ中：ゴースト矩形横に `W × D mm`（例: `3640 × 2730 mm`）を表示。
   - 壁描画／伸縮中：線分中央付近に長さ `L mm` を表示。
   - 確定済み部屋ラベル：室名の下に概算面積（ポリゴン座標からの表示用面積 `m²`）を表示。
5. **壁への建具スナップ視覚ガイド**: `place_opening` 選択中、壁上ポインター移動時に配置予定位置の仮ゴーストを表示。

---

## 4. Properties インスペクタ＆敷地タブ拡充（Phase 16）

### 4.1 `PropertiesPanel.tsx`（生 JSON `<pre>` 全廃）
UE / Visual Studio 風に `<details open>` 等の折りたたみカテゴリセクションで整理し、ロック継承時（`is_effectively_locked == true`）は編集入力・削除ボタンをすべて `disabled` にする。

| 選択状態 | 表示カテゴリ・編集項目 | 発行コマンド / パッチ |
| :--- | :--- | :--- |
| **未選択 (`none`)**<br>※建物全体設定 | ・プロジェクト名 / リビジョン<br>・工法（木造軸組 / 2×4 / 鉄骨 / RC）<br>・モジュールグリッド（尺910 / メーター1000 / カスタム）<br>・建物配置オフセット（X / Y mm）<br>・屋根設定（形状・勾配・軒の出・棟高さ） | `update_building_meta` / `update_roof` |
| **敷地 (`site`)** | ・方位角、建ぺい率上限、容積率上限、絶対高さ制限<br>・ロック切替 | `update_site` / `set_lock` |
| **屋根 (`roof`)** | ・屋根形状、勾配（1/10寸）、軒の出 (mm)、棟高さ (mm)<br>・ロック切替 | `update_roof` / `set_lock` |
| **階 (`floor`)** | ・階名、FL 高さ (mm)、階高 (mm)、基準天井高 (mm)<br>・ロック切替、階削除ボタン | `update_floor` / `remove_floor` / `set_lock` |
| **部屋 (`room`)** | ・室名、部屋種別 (`RoomKind`)、吹抜フラグ (`is_void`)、天井高上書き (mm)、メモ<br>・ロック切替、削除ボタン | `update_room` / `remove_room` / `set_lock` |
| **壁 (`wall`)** | ・役割 (`exterior` / `interior_partition`)、壁厚 (mm)、壁高 (mm)、耐力壁フラグ<br>・ロック切替、削除ボタン | `update_wall` / `remove_wall` / `set_lock` |
| **建具 (`opening`)** | ・種別 (`OpeningKind`)、幅 (mm)、高さ (mm)、下端高 (mm)、勝手 (`SwingSide`)、開き方向 (`SwingDirection`)<br>・ロック切替、削除ボタン | `update_opening` / `remove_opening` / `set_lock` |
| **柱 (`column`)** | ・柱種別 (`post` / `through`)、幅 (mm)、奥行 (mm)、位置 X/Y (mm)<br>・ロック切替、削除ボタン | `update_column` / `remove_column` / `set_lock` |
| **階段 (`stair`)** | ・階段種別 (`straight` / `l_shaped` / `u_shaped`)、幅 (mm)、段数、蹴上 (mm)、踏面 (mm)、接続元/先階<br>・ロック切替、削除ボタン | `update_stair` / `remove_stair` / `set_lock` |

### 4.2 `SiteConfigTab.tsx` 拡充
- **土地形状（敷地境界）**: 矩形敷地の簡易入力（間口 X mm × 奥行 Y mm 入力＋「矩形を適用」ボタン）＋ 頂点ポリゴン座標編集テーブル（行追加/削除）。
- **道路付け（接道辺）**: `edge_index`、道路幅員 (mm)、セットバック要否の追加/削除/編集。
- **建物配置オフセット（X/Y mm）** および **屋根の軒の出 (mm)・棟高さ (mm)** の編集フォーム。
