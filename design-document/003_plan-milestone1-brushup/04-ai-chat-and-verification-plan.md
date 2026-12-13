# 04. AI チャット UI と実装後検証計画（Phase 17 対象）

本書は、VS Code / Antigravity 風の対話型 AI チャット UI の仕様、および Phase 14〜17 実装完了後に実施する自動テスト・手動受入チェックリストを定める。

---

## 1. AI チャット UI 仕様（Phase 17）

### 1.1 課題と方針
現在の `AiChatPanel.tsx` は単発プロンプト入力ボックスとステータス文字列のみで、これまでの設計指示や AI の応答・提案履歴を遡れない。VS Code / Antigravity Editor のチャット体験に合わせ、**セッション内会話スレッド＋インライン差分プレビュー**へ刷新する。

### 1.2 会話履歴モデル（`uiStore.ts`）
```typescript
export type AiChatMessage =
  | { id: string; role: "user"; text: string; timestamp: string }
  | {
      id: string;
      role: "assistant";
      text: string;
      runId?: string;
      outcome?: "waiting_for_approval" | "applied" | "rejected" | "escalated" | "cancelled" | "error";
      diagnostics?: string[];
      timestamp: string;
    };
```
- **BYOK 隔離原則**: `AiChatMessage` および `uiStore` には API キー平文や `SecretRef` 解決値を一切格納しない。
- **インライン差分カード**: `viewModel.pending_ai_diff` が存在する間はチャットタイムライン最下部（入力欄直上）に `AiDiffPreviewCard` を表示し、`[承認して適用]` / `[却下]` の操作結果をメッセージ履歴へ追記する。
- **入力 UX**:
  - 履歴が空のとき、クリックで入力欄へセットできる **クイックプロンプト例チップ**（例：「1F に 16 帖の LDK と水回りを配置」「2F に主寝室と洋室 2 室を追加」）を表示。
  - `Ctrl+Enter`（macOS `Cmd+Enter`）で送信。生成中は送信を無効化し `[キャンセル]` ボタンを表示。

---

## 2. 実装後の自動検証計画（CI ゲート）

Phase 14〜17 の各コミットおよび最終完了時に、以下の決定論的チェックをすべてエラー・警告 0 件で通過させる。

```powershell
# Rust Core / Tauri 品質ゲート
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Frontend 品質ゲート
npm --prefix frontend run lint
npm --prefix frontend run typecheck
npm --prefix frontend run test
npm --prefix frontend run build
```

### 追加する自動テストケース

| ID | 対象 | テスト種別 | 検証内容 |
| :--- | :--- | :--- | :--- |
| `T-R01` | `hap-model` / `hap-app-api` | Rust 単体 | `starter_project` および `AppController::new_empty` / `NewProject` で `1F` が自動生成され、`active_floor_id` が `Some(1F)` になること |
| `T-R02` | `hap-app-api` | Rust 単体 | `ViewModel` に `construction_method` と `FloorViewDto.default_ceiling_height_mm` が正しく投影されること |
| `T-F07` | `FloorplanCanvas` | Vitest / RTL | 起動直後（初期 `1F` あり）に部屋（外周壁同時生成 ON/OFF）・壁・柱・建具・階段を配置でき、それぞれ単一 `ApplyHumanPatch` が発行されること |
| `T-F08` | `TopToolbar` / `LeftSidebar` | Vitest / RTL | `[+階追加]` で `AddFloor` が発行され、2F へ切り替えられること |
| `T-F09` | `App` / `PropertiesPanel` | Vitest / RTL | `Delete` キーまたは Properties 削除ボタンで選択要素の `Remove*` パッチが発行されること（ロック中は削除不可） |
| `T-F10` | `PropertiesPanel` | Vitest / RTL | 建物全体（未選択）・階・柱・階段を選択したとき生 JSON ではなく専用編集フォームが表示され、`Update*` パッチが発行されること |
| `T-F11` | `coords.ts` | Vitest | `computeFitViewport` が敷地境界ポリゴン（例: 15000×15000mm）を画面内に収める中心座標・倍率を返すこと |
| `T-F12` | `AiChatPanel` | Vitest / RTL | プロンプト送信→差分承認/却下で会話履歴スレッドにユーザー発言と結果が記録されること |

---

## 3. 実装後の手動受入チェックリスト（実機デスクトップ検証）

Tauri デスクトップアプリを起動し（`cargo run -p hap-tauri --features custom-protocol` 等）、以下の全項目を確認する。

### A. 起動・初期状態・レイアウト（VS Code 方針）
- [ ] **M-01 起動直後の状態**: 起動直後に `階: 1F (1F)` が選択されており、敷地全体（破線＋接道オレンジ線）がキャンバス中央に収まっている。
- [ ] **M-02 ペイン開閉・リサイズ**: 左サイドバー・右サイドバー・下部パネルの開閉トグルとドラッグリサイズが滑らかに動作する。
- [ ] **M-03 ActivityBar**: アイコンクリックで左サイドバー（モデル階層 / 作図パーツ）が切り替わり、敷地タブ・BYOK 設定モーダルが開ける。

### B. 手動 2D 間取り作成（SketchUp / 3D ホームデザイナー方針）
- [ ] **M-04 部屋＋壁の配置**: 左パレットで「LDK」を選び「外周壁を同時作成 ON」でドラッグするとリアルタイム寸法が表示され、確定後に部屋と 4 辺の壁が生成される。
- [ ] **M-05 建具・柱・階段の配置**: 建具（片開きドア・窓等）を壁上クリックで配置でき、柱・階段も配置できる。
- [ ] **M-06 移動・リサイズ・削除**: 部屋の移動・4 角リサイズ、壁端点ドラッグ、および `Delete` キーでの削除ができる。
- [ ] **M-07 複数階管理**: `[+階追加]` で 2F を追加し、1F / 2F を切り替えてそれぞれ作図できる。
- [ ] **M-08 Undo / Redo**: `Ctrl+Z` / `Ctrl+Y`（およびツールバーボタン）で操作が確実に戻り・やり直せる。

### C. Properties・敷地・立体基礎データ・ロック（UE / VS 方針）
- [ ] **M-09 Properties 網羅**: 未選択（建物全体）・階・部屋・壁・建具・柱・階段のすべてでフォーム編集ができ、生 JSON 表示が残っていない。
- [ ] **M-10 敷地・立体データ編集**: 土地の間口/奥行・接道辺・方位・建ぺい率/容積率・屋根（形状/勾配/軒の出/棟高）・階高/天井高・工法を編集して反映できる。
- [ ] **M-11 ロック保護**: 部屋・壁・階をロックすると、Properties 編集・削除・移動が無効化され、南京錠アイコンが表示される。

### D. リアルタイム概算・診断・ファイル保存
- [ ] **M-12 リアルタイム概算**: 部屋を追加・リサイズすると下部ステータスバーの延床面積（`m²` / 坪）と概算金額が即時更新される。
- [ ] **M-13 診断ジャンプ**: 整合性警告を下部パネルでクリックすると、該当階へ切り替わり対象座標へパン＆ハイライトされる。
- [ ] **M-14 保存と再読み込み**: `.hap-savefile` に保存してアプリ再起動後に開いた際、全階・部屋・壁・建具・柱・階段・敷地・屋根・ロック状態が完全に復元される。

### E. AI 連携・BYOK・安全装置
- [ ] **M-15 BYOK 隔離**: API キーを保存後、画面・ViewModel・チャット履歴・AI トレースにキー平文が一切露出しない。
- [ ] **M-16 AI 間取り提案と承認/却下**: AI Chat から自然言語で間取り変更を指示すると、チャット履歴に表示され、キャンバス上に緑/青/赤の差分プレビューが出る。承認で反映、却下で破棄される。
- [ ] **M-17 ロック要素の AI 保護**: ロックした部屋/階に対する AI 変更提案が Core 側で拒否・リトライ／エスカレーションされ、上書きされない。
