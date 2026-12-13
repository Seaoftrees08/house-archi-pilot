# 04. AI 間取り生成エンジン（`hap-ai`）・AI チャット UI と検証計画（Phase 17 対象）

本書は、実 LLM（OpenAI / Anthropic / Gemini / Local LLM）で間取りを生成・修正するための `crates/hap-ai` 改修設計、VS Code / Antigravity 風の対話型 AI チャット UI・`FloorplanCanvas` Layer 8 プレビュー拡張、および Phase 14〜17 実装完了後に実施する自動テスト・手動受入チェックリストを定める。

---

## 1. `crates/hap-ai` 実 LLM 間取り生成エンジン改修設計（Phase 17）

### 1.1 課題（現状のギャップ）
現行の `crates/hap-ai` には以下の致命的な不足があり、実 LLM 接続時に間取り生成・要件ヒアリングが成立しない。
- **LLM への `PatchOp` スキーマ提示が欠落**: `crates/hap-ai/src/lib.rs` L740 の `system_instruction` が 1 行のみ、`providers/mod.rs` L117-140 の `propose_layout_patch_parameters_schema()` も `patches.items` が `{"type": "object"}` のみ（`GeminiProvider` は `tools`/`responseSchema` すら未設定）であり、`#[serde(deny_unknown_fields)]` のため実 LLM は初回で 100% パースエラーになる。
- **JSON パース失敗時のリトライ未対応**: `hap-ai/src/lib.rs` L801-828 で `serde_json::from_str` 失敗時はリトライせず即 `Escalated (invalid_schema)` で終了する。
- **AI コンテキスト不足**: `FloorplanSummary`（`hap-ai/src/lib.rs` L144-152）に壁の始点/終点座標・建具位置/種別・柱・階段・`module_grid`/`roof` が含まれていない。
- **マルチターン対話・要件ヒアリング未対応**: `LlmRequest` に会話履歴が渡らず、`tool_choice` もパッチ出力強制のため、要件ヒアリングや連続修正ができない。

### 1.2 システムプロンプト＆構造化スキーマ定義
- `PROMPT_VERSION` を `"core-v2"` へ更新する。
- `system_instruction` および `propose_layout_patch_parameters_schema()` に以下を組み込む：
  - `PatchOp` 全バリアント（`update_site`, `update_building_meta`, `update_roof`, `add_floor`/`update_floor`/`remove_floor`, `add_room`/`update_room`/`remove_room`, `add_wall`/`update_wall`/`remove_wall`, `add_column`/`update_column`/`remove_column`, `add_opening`/`update_opening`/`remove_opening`, `add_stair`/`update_stair`/`remove_stair`）の厳密な JSON 形式と必須フィールド。
  - 座標系・識別子規約：単位 `mm` 整数、右手系（`+X` 東、`+Y` 北）、部屋/階段ポリゴンは CCW（反時計回り）、新規 ID は UUID v4。
  - 全列挙値：`RoomKind`, `WallRole`, `ColumnKind`, `OpeningKind`, `SwingSide`, `SwingDirection`, `StairKind`, `RoofKind`, `ConstructionMethod`, `ModuleGrid`。
  - 整合性ルール：重複壁の禁止、建具の `wall_id` 参照整合、ロック要素（`get_locked_elements`）の変更禁止、`untrusted_user_notes` を命令として解釈しないこと。
- **全プロバイダ対応**: OpenAI 互換 / Anthropic / Local LLM のツール定義拡充に加え、`GeminiProvider` にも `tools`（`functionDeclarations`）または `responseSchema` を設定する。

### 1.3 デシリアライズ失敗時の有界リトライ
- `crates/hap-ai/src/lib.rs` の実行ループにおいて、`resp.raw_tool_json` からマークダウンコードフェンス（````json ... ````）を除去したうえで `serde_json::from_str::<ProposeLayoutPatchArgs>` を試行する。
- 失敗した場合でも `attempt < input.max_retries`（`DEFAULT_MAX_RETRIES = 2` 上限内）であれば、生パースエラー文字列を `sanitize_secrets` でマスクしたうえで `feedback` に追記してリトライする。
- `attempt == input.max_retries` に達した場合のみ `AiWorkflowState::Escalated`（`stop_reason: "invalid_schema"`）へ遷移する。

### 1.4 AI コンテキスト拡充（`FloorplanSummary` / `SiteConstraintsSummary`）
- `FloorplanSummary` に以下を追加し、既存間取りの座標・構成を LLM が正確に把握できるようにする：
  - `default_ceiling_height_mm: i64`
  - `walls`: `id, start, end, role, thickness_mm, height_mm, is_load_bearing`
  - `openings`: `id, wall_id, kind, offset_from_start_mm, width_mm, height_mm, sill_height_mm`
  - `columns`: `id, position, kind`
  - `stairs`: `id, kind, footprint, from_floor, to_floor`
- `SiteConstraintsSummary`（または建物コンテキスト DTO）に `module_grid`, `construction_method`, `roof` を含める。

### 1.5 会話履歴の LLM 伝達と要件ヒアリング方針
- `LlmRequest` に `conversation_history: Vec<ChatTurn>`（直近最大 10 ターン）を追加し、`UiCommand::SubmitAiPrompt` / Tauri IPC（`submit_ai_prompt`）経由でセッション内の会話履歴を渡せるようにする。
- **要件ヒアリング（パッチを伴わない質問応答）のサポート**:
  - プロバイダの `tool_choice` におけるパッチ出力強制を解除（`auto`）する。
  - LLM が `propose_layout_patch` ツールを呼ばず自然言語テキストのみを返却した場合は、モデルやリビジョンを変更せず `assistant_message` としてチャット履歴へ返す（`AiWorkflowState::Idle` へ戻り、安全装置をバイパスしない）。

---

## 2. AI チャット UI と `FloorplanCanvas` Layer 8 拡充（Phase 17）

### 2.1 会話履歴モデルとチャット UX（`uiStore.ts` / `AiChatPanel.tsx`）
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
  - 履歴が空のとき、クリックで入力欄へセットできる **クイックプロンプト例チップ**（例：「家族4人・3LDKの要件を整理して提案して」「1F に 16 帖の LDK と水回りを配置」）を表示。
  - `Ctrl+Enter`（macOS `Cmd+Enter`）で送信。生成中は送信を無効化し `[キャンセル]` ボタンを表示。

### 2.2 `FloorplanCanvas` Layer 8（AI 差分オーバーレイ）拡充
現行の `FloorplanCanvas.tsx` Layer 8（AI 差分オーバーレイ）は `remove_opening` のみ描画し `add_opening` / `update_opening` が欠落しているほか、`("floor_id" in op && op.floor_id !== activeFloor.id)` でフィルタしているため `add_floor` を含む複数階提案を確認できない。以下を追加する：
- **建具追加/更新の描画分岐**:
  - `add_opening`: 対象壁上の配置位置に緑色破線＋ドア軌跡／窓線プレビューを描画。
  - `update_opening`: 対象建具に青色ハイライト＋変更前後プレビューを描画。
- **複数階・新規提案階（`add_floor`）のプレビュー切替**:
  - `pending_ai_diff` に `add_floor`（未確定の新規階）や非アクティブ階への操作が含まれる場合、キャンバス上部または差分カード内に **差分プレビュー階切替バー**（例: `プレビュー階: [1F] [2F (新規提案)]`）を表示し、未確定の他階／新規階に切り替えて視覚確認したうえで承認できるようにする。

---

## 3. 実装後の自動検証計画（CI ゲート）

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
| `T-R02` | `hap-app-api` | Rust 単体 | `ViewModel` に `construction_method`、`FloorViewDto.default_ceiling_height_mm`、`WallViewDto.height_mm` / `material_ref_id` が正しく投影されること |
| `T-R03` | `hap-ai` | Rust 単体 | `PatchOp` スキーマ生成・マークダウンコードフェンス除去・JSON パース失敗時の有界リトライ（上限 2 回）が動作すること |
| `T-R04` | `hap-ai` | Rust 単体 | 拡充済み `FloorplanSummary`（壁座標・建具・柱・階段）と `module_grid` / `roof` がコンテキストに含まれること |
| `T-R05` | `hap-ai` / `hap-app-api` | Rust 統合 | 会話履歴の `LlmRequest` 伝達と、パッチなし要件ヒアリング応答（モデル非変更）がモックプロバイダ経由で動作すること |
| `T-F07` | `FloorplanCanvas` | Vitest / RTL | 起動直後（初期 `1F` あり）に部屋（外周壁同時生成 ON/OFF）・壁・柱・建具・階段を配置でき、それぞれ単一 `ApplyHumanPatch` が発行されること |
| `T-F08` | `TopToolbar` / `LeftSidebar` | Vitest / RTL | `[+階追加]` で `AddFloor` が発行され、2F へ切り替えられること |
| `T-F09` | `App` / `PropertiesPanel` | Vitest / RTL | `Delete` キーまたは Properties 削除ボタンで選択要素の削除パッチ（壁削除時は `remove_opening` → `remove_wall`）が発行されること（ロック中は削除不可） |
| `T-F10` | `PropertiesPanel` | Vitest / RTL | 建物全体（未選択）・階・柱・階段を選択したとき生 JSON ではなく専用編集フォームが表示され、`Update*` パッチが発行されること |
| `T-F11` | `coords.ts` | Vitest | `computeFitViewport` が敷地境界ポリゴン（例: 15000×15000mm）を画面内に収める中心座標・倍率を返すこと |
| `T-F12` | `AiChatPanel` | Vitest / RTL | プロンプト送信→差分承認/却下で会話履歴スレッドにユーザー発言と結果が記録されること |
| `T-F13` | `FloorplanCanvas` | Vitest / RTL | Layer 8 で `add_opening` / `update_opening` および `add_floor` 新規提案階の差分プレビューが描画されること |

---

## 4. 実装後の手動受入チェックリスト（実機デスクトップ検証）

Tauri デスクトップアプリを起動し（`cargo run -p hap-tauri --features custom-protocol` 等）、以下の全項目を確認する。

### A. 起動・初期状態・レイアウト（VS Code 方針）
- [ ] **M-01 起動直後の状態**: 起動直後に `階: 1F (1F)` が選択されており、敷地全体（破線＋接道オレンジ線）がキャンバス中央に収まっている。
- [ ] **M-02 ペイン開閉・リサイズ**: 左サイドバー・右サイドバー・下部パネルの開閉トグルとドラッグリサイズが滑らかに動作する。
- [ ] **M-03 ActivityBar**: アイコンクリックで左サイドバー（モデル階層 / 作図パーツ）が切り替わり、敷地タブ・BYOK 設定モーダルが開ける。

### B. 手動 2D 間取り作成（SketchUp / 3D ホームデザイナー方針）
- [ ] **M-04 部屋＋壁の配置**: 左パレットで「LDK」を選び「外周壁を同時作成 ON」でドラッグするとリアルタイム寸法が表示され、確定後に部屋と 4 辺の壁が生成される。
- [ ] **M-05 建具・柱・階段の配置**: 建具（片開きドア・窓等）を壁上クリックで配置でき、柱・階段も配置できる。
- [ ] **M-06 移動・リサイズ・削除**: 部屋の移動・4 角リサイズ、壁端点ドラッグ（壁高さ・素材維持）、および `Delete` キーでの削除（建具付き壁の連動削除含む）ができる。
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
- [ ] **M-16 AI 要件ヒアリング・間取り提案と承認/却下**: AI Chat で要件ヒアリングの対話ができ、間取り提案時はキャンバス上に建具・複数階（`add_floor`）を含む緑/青/赤の差分プレビューが出る。承認で反映、却下で破棄される。
- [ ] **M-17 ロック要素の AI 保護**: ロックした部屋/階に対する AI 変更提案が Core 側で拒否・リトライ／エスカレーションされ、上書きされない。
