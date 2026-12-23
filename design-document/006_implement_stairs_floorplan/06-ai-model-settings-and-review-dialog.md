# 06. AI モデル設定 UI 刷新（1 プロバイダ複数モデル登録）＆ レビュー時モデル選択ダイアログ設計（Slice A）

本書は、**Slice A** の中核として、Milestone 1.5b 実機運用で判明した BYOK 設定画面およびレビュー AI 起動 UX の分かりにくさを解消するための詳細設計を定める。
**`AiSettings` / `ProviderProfile` の永続スキーマに対する破壊的変更は不要** であり、既存 `ProviderProfile.secret_ref` の共有参照構造を最大限に活かす設計とする。

---

## 1. 現状の課題（実機・コード実測）

1. **1 プロバイダから複数モデルを登録しにくい**（`frontend/src/panels/AiSettingsModal.tsx`）
   - 現行「クイック設定（3ステップ）」は `defaultProfileIdForKind(kind)`（例：`gemini_default`）を固定使用するため、Google AI Studio の API キー 1 つで `helium` / `hydrogen` / `neon` 等を別モデルとして登録しようとすると同一プロファイルを上書きしてしまう。
   - 複数モデルを登録するには最下部の折りたたみ `<details>`（「詳細設定」）を開いて手動で `プロファイルID` を別名変更する必要があり、直感的でない。
2. **設定画面にレビュー設定や詳細設定が縦長に混在し見つけにくい**
   - `dialog.modal-dialog`（`max-height: 85vh`）の中で「クイック設定」の下に「レビュー AI（客観レビュー）」が隠れ、どこで設定すればよいか視認しづらい。
3. **レビュー実行のたびに事前設定を強いられる**（`crates/hap-app-api/src/lib.rs`, `crates/hap-tauri/src/gui.rs`, `frontend/src/panels/AiDiffPreviewCard.tsx`）
   - 現行「別 AI にレビューさせる」ボタンは `ai_settings.reviewer_profile_id` が事前未設定だと無効化され、手動レビュー時に「今回はこのモデルでレビューしたい」をその場で選べない。

---

## 2. 設計方針

1. **AI モデル管理は設定画面に一元化**:
   - **設定画面（`AiSettingsModal.tsx`）**: プロバイダ認証（API キー / エンドポイント / CLI）の登録と、そのプロバイダで利用する **複数モデルの個別登録／削除**、および任意で「自動壁打ちレビュー設定」を扱う。
   - **チャット画面（`AiChatPanel.tsx`）**: 既存モデルピッカーで、設定画面に登録された全モデル（例：`Gemini / helium`, `Gemini / hydrogen`, `Gemini / neon`, `Anthropic / claude-sonnet-4-5`）をワンクリック切替するのみ。
2. **1 プロバイダ（1 API キー）× 複数モデルの独立プロファイル登録（スキーマ破壊なし）**:
   - 既存の `ProviderProfile` が各プロファイルから `secret_ref: Option<SecretRef>`（例：`key_id = "gemini_api_key"`）を共有参照できる構造をそのまま活用する。
   - モデル追加時のプロファイル ID は自動採番（例：`{kind}:{slugified_model_name}`、重複時は `-2` 等を付与）し、ユーザーが手動でプロファイル ID を意識する必要をなくす。
3. **レビューボタン押下時のモデル選択ダイアログ（「どのモデルでレビューしますか？」）**:
   - 差分プレビューカードの **「別 AI にレビューさせる」ボタン** は **登録済みモデルが 1 つ以上あれば常に有効** とし、押下時にモデル選択ダイアログ（`ReviewModelPickerModal.tsx`）を開く。

---

## 3. UI 設計（`frontend`）

### 3.1 `AiSettingsModal.tsx` の刷新（2 タブ構成＆共有キー削除保護）

1. **タブ 1「プロバイダ・モデル登録」**:
   - **プロバイダ選択**: Google (Gemini / Google AI Studio), OpenAI, Anthropic, OpenRouter, Antigravity (`agy`), OpenCode, Local LLM, CLI
   - **接続・API キー設定（プロバイダ単位で 1 つ）**:
     - API キー入力＋`キーを保存`（プロバイダ共通の既定 `key_id` へ暗号化保存、保存済みバッジ表示）。
     - エンドポイント URL / CLI コマンド（必要なプロバイダのみ表示）。
   - **利用モデルの複数登録（同じ API キーを共有）**:
     - `モデル一覧を取得` ボタン（またはおすすめモデル一覧／カスタムモデル名手入力）から、複数モデルを個別追加（例：Google AI Studio の API キー 1 つで `gemini-4-helium`・`gemini-4-hydrogen`・`gemini-4-neon` を 3 件のモデルとして独立登録）。
     - 下部に **「登録済みモデル一覧（チャット＆レビューで利用可能）」** を表示し、表示名の編集・既定モデル指定・個別削除が 1 クリックで完結する。
   - **共有 `secret_ref`（API キー）のライフサイクル保護**:
     - **個別モデルの削除時**: プロファイルのみを `ai_settings.profiles` から削除し、**共有している暗号化ストア内の API キー（`secret_ref.key_id`）は削除しない**（同一キーを共有する他モデルの認証破壊を防止）。
     - **暗号化ストア管理からの API キー削除時**: 削除対象の `key_id` を参照している登録済みモデル一覧を検出し、**「このキーを削除すると以下のモデルが利用できなくなります: [Gemini / helium, Gemini / hydrogen, ...]」と確認ダイアログで警告表示** してから実行する。
2. **タブ 2「自動レビュー・詳細」**:
   - **自動壁打ちレビュー（条件付き展開 UI）**:
     - チェックボックス：`BlueprintFull 合格後に自動レビューを実行する`（既定 OFF、登録済みモデル 0 件時は無効化）。
     - **OFF のとき**: チェックボックスと 1 行注記（`※ 手動レビューはプレビュー画面のボタンから毎回モデルを選択できます`）のみを表示し、画面をすっきり保つ。
     - **ON にしたとき**: 直下に **「自動レビューに使用するモデル（登録済みモデルからのプルダウン）」** と **「最大ラウンド数（`1` / `2`）」** を展開表示する（ON 時はモデル選択を必須とし、アクティブモデル以外の別モデルを初期候補として自動セット。Rust Core の `AiSettings::validate()` でも必須性を強制する）。
   - **詳細設定・暗号化ストア管理**:
     - リトライ回数上限（`0..=2`）、タイムアウト秒数、Vault パスフレーズ解除、登録済み API キーの削除管理（上記参照中モデル警告付き）。
3. **CSS 改善（`frontend/src/styles/app.css`）**:
   - `dialog.modal-dialog` のヘッダー・タブを固定し、本文領域（`.modal-body`）に明示的に `overflow-y: auto` とスクロールバー視認性を確保する。

### 3.2 レビュー時モデル選択ダイアログ（`frontend/src/panels/ReviewModelPickerModal.tsx` 新設）

- **起動**: `AiDiffPreviewCard.tsx` の **「別 AI にレビューさせる」** ボタン押下。
- **表示内容**:
  - 見出し：**「どのモデルでレビューしますか？」**
  - 登録済みモデル一覧（ラジオ選択またはクリック選択）：
    - `PendingAiDiffViewModel.designer_profile_id` と一致するモデルに **`作成元モデル` バッジ** を表示し（チャット側で後からアクティブモデルを切り替えても作成元を正確に識別）、**作成元以外のモデル（前回レビューで使ったモデル優先）** を初期選択にする。
  - 補助チェック（任意）：`このモデルを次回レビューの既定候補にする`。
  - アクションボタン：`このモデルでレビュー開始` / `キャンセル`。
- **登録済みモデルが 0 件のとき**: ボタン無効＋「設定画面で AI モデルを登録してください」ツールチップ。

---

## 4. Rust Core / IPC 契約拡張（完全後方互換・Core 集約遵守）

### 4.1 `hap-ai` & `hap-app-api`（`crates/hap-ai/src/settings.rs`, `crates/hap-app-api/src/lib.rs`）
1. **`AiSettings::validate()` の不変条件強化（薄い UI 原則遵守）**:
   - 現行 `crates/hap-ai/src/settings.rs` の `AiSettings::validate()` は `reviewer_enabled == true && reviewer_profile_id == None` を許可している。
   - 本設計で **`AiSettingsError::MissingReviewerProfileWhenEnabled`** を追加し、Rust Core 側でも `reviewer_enabled == true` のときは有効な `reviewer_profile_id` が必須であることを強制検証する。
2. **`PendingProposal` / `PendingAiDiffViewModel` への作成元モデル ID 追加**:
   - `PendingProposal`（`#[serde(default, skip_serializing_if = "Option::is_none")]`）および `PendingAiDiffViewModel` に **`pub designer_profile_id: Option<String>`** を追加し、提案生成時点のプロファイル ID を確実に保持・配信する。
3. **`prepare_detached_ai_review` の引数拡張**:
   ```rust
   pub fn prepare_detached_ai_review(
       &mut self,
       session_id: &str,
       reviewer_profile_id: Option<&str>,
   ) -> Result<DetachedReviewInput, AppError>
   ```
   - `Some(id)` 指定時は `self.ai_settings.profiles` 内の存在を検証して使用、`None` 時は既存互換として `self.ai_settings.reviewer_profile_id` へフォールバック。

### 4.2 `hap-tauri` & Frontend IPC（`crates/hap-tauri/src/gui.rs`, `frontend/src/api/client.ts`）
- Tauri コマンド `request_ai_review(app, state, session_id: String, reviewer_profile_id: Option<String>)` へ後方互換拡張。
- Frontend `requestAiReview(sessionId: string, reviewerProfileId?: string | null)` から選択モデル ID を渡す。
- **Slice A 連動（手動レビュー品質の底上げ）**: `PendingProposal` に `source_blueprint` 等を保持し、手動レビュー修正でも生 mm パッチではなく `Stage3Blueprint` で再コンパイル（最大 1 回リトライ＋初回ベースライン比で累計 `-3` 点以内許容・前後スコア差分表示）する仕様と一体で実装する（詳細: [03 §4.2, §4.4](./03-static-circulation-and-stair-validation.md)）。

---

## 5. テスト計画（Slice A）

| テスト ID | 対象 | 検証内容 |
| :--- | :--- | :--- |
| `T-AIUI-01` | `hap-ai` | `AiSettings::validate()` が `reviewer_enabled == true && reviewer_profile_id == None` を `MissingReviewerProfileWhenEnabled` で拒否する。 |
| `T-AIUI-02` | `hap-app-api` | `prepare_detached_ai_review(session_id, Some(override_id))` が `ai_settings.reviewer_profile_id == None` でも指定モデルで正常動作し、存在しない ID は `ReviewPrecondition` で拒否。`PendingAiDiffViewModel.designer_profile_id` が作成元プロファイル ID を保持する。 |
| `T-AIUI-03` | `hap-ai` / `hap-app-api` | 同一 `secret_ref`（例：`gemini_api_key`）を共有する 3 件の `ProviderProfile`（`helium` / `hydrogen` / `neon`）が `AiSettings::validate()` を通過し、それぞれ別モデルとして解決される。 |
| `T-AIUI-04` | `frontend` (Vitest) | `AiSettingsModal`: 1 API キーから複数モデル追加・個別モデル削除時に共有 API キーが残ること・キー削除時に参照中モデル一覧が警告されること、自動レビュー OFF 時非表示／ON 時モデル選択展開を確認。 |
| `T-AIUI-05` | `frontend` (Vitest) | `AiDiffPreviewCard` + `ReviewModelPickerModal`: `reviewer_profile_id` 未設定でもレビューボタンが有効で、`designer_profile_id` に基づき作成元モデルバッジを表示し、選択モデル ID 付きで `requestAiReview(sessionId, selectedId)` が呼ばれる。 |
