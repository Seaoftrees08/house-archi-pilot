# アプリ内AI組み込み設計方針（In-App AI Architecture Policy）

本書は、`house-archi-pilot` 本体（製品側）に組み込むAI機能の設計方針・安全境界・実装標準を定める。
要件の全体像は [企画草案 (docs/draft.md)](../docs/draft.md)、開発ハーネス（コーディングエージェント用ルール）は [AGENTS.md](../AGENTS.md) を参照すること。

---

## 1. 基本思想（Model + Deterministic Rust Core）

アプリ内AIの信頼性は「巨大なプロンプト」ではなく、**LLMを囲むRust側のソフトウェア設計（ワークフロー・型・決定論的検証・承認制御）** で担保する。

| 役割分担 | 担当側 | 具体例 |
| :--- | :--- | :--- |
| **曖昧な推論・対話・案出し** | **LLM（AI）** | 施主への要件ヒアリング、自然言語からの間取り大枠生成、設計修正パッチの提案 |
| **厳密計算・整合性・安全制御** | **Rust Core（決定論的コード）** | 部屋の閉合チェック、寸法整合性、建具/家具干渉、上下階壁ズレ検査、構造/断熱/換気計算、数量集計、ロック保護、パッチ適用 |

> モデルに「寸法を正確に計算せよ」「ロックされた部屋を変えないよう気をつけよ」と**お願いするだけにしない**。正確性と制約は必ず Rust Core のコードで保証する。

---

## 2. 実行ワークフロー（Draft Tool Engine + Human-in-the-Loop）

間取り変更などの書き込みを伴うAI処理は、**Rust Core 内の隔離された下書き作業台（`DraftToolEngine`）** を介したフラットなツールループとして実行する。詳細仕様は [008: Draft Tool Engine ＆ MCP サーバー設計](./008_plan-mcp-and-draft-tool-engine/01-draft-tool-engine-and-mcp-architecture.md) を参照。

### 2.1 統合ツールループ（新規間取り生成・階再設計・局所修正・部分改修）
```text
ユーザー指示（自然言語）
  │
  ▼
[Rust] 入力検証 & コンテキスト構築（敷地条件・接道/主採光・現在モデル・ロック一覧・DesignBrief）
  │
  ▼ 隔離された下書き作業台（DraftWorkspace）上でツールを自律反復（推奨順案内・必須順序強制なし）
  ├─ Read / 計画: get_project_context / calculate_area_budget / plan_architectural_zoning / inspect_draft
  ├─ 初期構築: apply_draft_blueprint（グリッド Blueprint → 決定論コンパイル＋検証＋ASCII グリッド返却）
  ├─ 局所修正（二層）:
  │   ├─ 新規/階再設計下書き: reassign_draft_cells / resize_draft_room / adjust_draft_opening / adjust_draft_stair
  │   └─ 既存図面の小改修: apply_draft_patch（mm 単位 PatchOp＋非退行検証）
  ├─ 検証分離（hap-validator）:
  │   ├─ Hard Error（幾何・構造・ロック・孤立部屋・極端廊下肥大等）→ 確定拒否、局所修正を継続
  │   └─ Soft Warning（軽微廊下比率超過・バランス等）→ 1〜2 手の有界改善を試み、残存しても最良ドラフト（best_valid_draft）として保持
  ├─ 有界打ち切り: max_tool_steps（既定 10、設定範囲 3..=20）到達、または同一 Hard Error 2 回連続で即終了
  │   ├─ best_valid_draft（Hard Error 0）あり ──► 警告一覧付きで WAITING_FOR_APPROVAL へ提示（白紙終了を防止）
  │   └─ 有効ドラフトなし ────────────────────► 診断理由付きで人間へエスカレーション
  │
  ▼（submit_draft_for_approval または最良ドラフト救済）
[App State] WAITING_FOR_APPROVAL（UI で変更差分＋品質警告をプレビュー表示し、アプリ層で停止）
  │   └─ （任意・Phase 1.5b）プレビューから別 AI プロファイルへ Read-Only 客観レビュー依頼
  ▼（人間が承認操作）
[Rust] 冪等性キー確認 → 単一データモデルへアトミック適用 → 変更履歴・トレース・アクティビティ記録
```

### 2.2 既存図面の部分修正（`apply_draft_patch` / `propose_layout_patch` ＋ 非退行検証）
- 窓追加・壁移動・部屋名変更・グリッド外手動編集を含む図面の小改修は `apply_draft_patch`（mm 単位 `PatchOp`）を用いる。
- `hap-validator` は `ValidationProfile::IncrementalPatch` で実行し、幾何・構造・ロック違反は常時 `Error`、`PLAN-*` は **既存違反を悪化させない（非退行）** のみ `Error`（編集前から残存していた未完成違反は `Warning`）として扱う。

### 設計上の必須制約
- **プロンプト待ち禁止**: 「ユーザーの承認を待ってから反映せよ」をプロンプトだけで制御せず、アプリケーション状態（`WAITING_FOR_APPROVAL`）として強制停止させる。
- **有界ループと暴走防止**: 1 ターンのツール実行回数は `max_tool_steps`（既定 `10`・設定可能範囲 `3..=20`）で上限管理し、同一 Hard Error が **2 回連続** で解消しない場合は即打ち切る。
- **直接上書き禁止**: BYOK HTTP 経由・アプリ内蔵 MCP（Mode 1）・外部 MCP クライアント（Mode 2）のいずれにおいても、AI は隔離された下書き・差分提案のみを生成し、人間の承認なしに確定モデルや元 `.hap-savefile` を更新しない。
- **Hard / Soft 分離と Fail-Closed の両立**: 幾何・構造・ロック・孤立部屋等の致命制約は `hap-validator`（Core 正本）で Fail-Closed（`Error`）を徹底しつつ、設計トレードオフ領域のソフト品質（軽微な廊下比率超過等）は `Warning`＋スコア減点として人間判断へ委ねる。

---

## 3. ツール設計と出力契約（Narrow Tools & Strict Schema）

### 狭い責務のツール分離（Read と Write提案の分離）
万能ツール（例：`edit_building(action, options)`）は誤用とテスト困難を招くため避け、責務を細分化する。

- **Read系（副作用なし）**:
  - `get_project_context()` : 敷地・方位・法規制・既存間取り・ロック一覧・`DesignBrief`・動線方針を一括取得（LLM / MCP へ公開する統合 Read ツール。既存の `get_site_constraints` / `get_floorplan_summary` / `get_locked_elements` は Rust Core 内部ヘルパー関数として維持する）
  - `calculate_area_budget(...)` : 敷地法規・既存 `ModuleGrid`・設備最小形状を踏まえた各階外形マス数と部屋別面積バジェットの決定論的計算
  - `inspect_draft(floor?)` : 下書き作業台の ASCII グリッド・各室畳数・廊下/収納率・Hard/Soft 診断・品質スコアの取得
  - `review_floorplan(...)` : （Phase 1.5b）Rust 検証通過済み図面に対する別 AI プロファイルの Read-Only 客観レビュー構造化出力
- **Draft 操作系（隔離された下書きのみ編集・確定モデル不変）**:
  - `plan_architectural_zoning(...)` : 骨格コア・各階ボリュームのゾーニング検証
  - `apply_draft_blueprint(...)` : グリッド Blueprint の初期構築・決定論コンパイル＆検証
  - `reassign_draft_cells(...)` / `resize_draft_room(...)` / `adjust_draft_opening(...)` / `adjust_draft_stair(...)` : 下書きグリッド上の局所修正（全文再生成の回避）
  - `apply_draft_patch(...)` : 既存図面の小改修向け mm 単位差分パッチの下書き適用＆非退行検証（グリッド系とは下書きセッション内で排他）
  - `reset_draft()` : 下書きモード切替・Mode 2 常駐プロセスでの次ターン初期化
- **Write 提案・対話系（プレビュー提出またはヒアリングでターン終了・直接確定しない）**:
  - `submit_draft_for_approval(rationale, use_best_valid_draft?)` : 既定では現在の下書きが Hard Error 0 件の場合のみ受理し、Rust Core 側で `idempotency_key` を自動採番して `WAITING_FOR_APPROVAL`（差分プレビュー＋警告一覧）として提出
  - `ask_user_questions(...)` : クリック選択式ヒアリング質問カードの提示
  - `propose_design_brief(...)` / `propose_circulation_preferences(...)` : 設計思想 7 軸・動線方針の承認制更新提案

### 厳格なスキーマと拒否ルール
- LLMの出力・ツール引数は `additionalProperties: false` 相当の厳格な JSON Schema（Rust `serde` 型）でデシリアライズし、未知フィールド・未知アクションは即拒否する。
- **ロック保護の機械的強制**: パッチ対象ID、または対象を含む部屋・階にロックフラグが立っている場合、Rust 側で即座に `LockedElementViolation` エラーとして弾く。
- **冪等性**: パッチ適用リクエストには `idempotency_key` を付与し、承認ボタン連打や再送による二重適用を防ぐ。

---

## 4. メモリ設計（4分類の分離）

施主との長期的な設計検討を支えるため、全情報を1つのベクトルDBに混ぜず、用途別に4層へ分離する。

| メモリ種別 | 保持内容の例 | 保存場所 | 取得方法 |
| :--- | :--- | :--- | :--- |
| **1. セッション状態** | 現在の相談目標、未承認差分、直近の整合性エラー | ランタイムメモリ（会話セッション） | 厳密読み出し |
| **2. 構造化ファクト** | 建築データモデル、敷地条件、ロック状態、選択建材、設計方針メタデータ（`DesignBrief`：約 150〜300 トークン）、サニタイズ済みアクティビティ経緯（`AiActivityItem`） | プロジェクト保存データ（ZIP内JSON） | ID・キーによる厳密取得 |
| **3. セマンティック記憶** | 「家事動線重視」「明るいLDK希望」等の施主の傾向 | ローカルメモリストア（確信度・根拠・有効期限付き） | 非同期抽出・関連度検索 |
| **4. 生データ（成果物）** | 参考画像、敷地図PDF、出力図面、3Dビュー用アセット | プロジェクトZIP / ローカルストレージ | パス・IDの明示参照 |

### メモリ運用ルール
- 確定した設計事実（構造化ファクト）は即時保存し、セマンティック記憶の抽出は対話レスポンスを阻害しないよう**非同期**で行う。
- セマンティック記憶には「出典セッション・更新日時・確信度」を保持し、**施主（ユーザー）が一覧確認・修正・削除できるUI**を提供する。

---

## 5. BYOK（Bring Your Own Key）とセキュリティ境界

- **プロバイダ抽象化と MCP 統合**: OpenAI / Anthropic Claude / Google Gemini / OpenRouter / ローカルLLM / CLI連携（`agy` / `claude` / `codex` 等）はすべて **Rust Core 内の共通 `DraftToolEngine` および LLM クライアントトレイト** に集約する。対応 CLI には独立ローカル stdio MCP サーバー（`hap-mcp`）をセッション限定の一時設定で動的接続し（Mode 1）、非対応 CLI はテキストエンベロープへフォールバックする。
- **外部 MCP クライアント連携の境界（Mode 2）**: 設定画面の「外部 MCP 連携を受け入れる」トグルによる**明示オプトイン（既定 OFF）**とし、ON 時のみ Loopback HTTP（`127.0.0.1:<ephemeral_port>`）＋起動毎ランダム Bearer トークン＋`Host`/`Origin`/サイズ制限防御＋PID 付き discovery ファイルで接続する。GUI 側（`hap-app-api`）は外部の検証結果を信頼せず必ず自ら `dry_run`・ロック保護・`hap-validator` 再検証と `base_revision`/既存未承認提案の `409 Conflict` 制御を実行したうえで `WAITING_FOR_APPROVAL` へ登録する。GUI 未起動時は元 `.hap-savefile` を直接上書きせず別名提案／ドラフトファイル出力へフォールバックする。
- **秘密情報の隔離**: APIキー・認証トークンはOSの安全な資格情報ストア（またはユーザー設定暗号化領域）で管理し、LLMのプロンプト・コンテキスト・監査ログ・`hap-mcp` 一時ファイルには絶対に出力しない。
- **外部公開APIとの整合**: 利用者が使用する各AIサービスの利用規約に準拠し、ローカル完結モデル利用時は外部送信を行わないことを保証する。

---

## 6. 評価（Evals）と可観測性（Observability）

### 2軸の評価基準と 2 層 Evals 基盤
1. **Outcome（結果の正しさ）**: Fail-Closed 通過率、ロック要素非改変率（100%必須）、未割当空白面積（目標 `0m²`）、階別廊下率、孤立部屋数（目標 `0`）、Reward Hacking 減点、施主要件の充足度。
2. **Trajectory（経路の健全性）**: 無駄なツール呼び出しの有無、自己修正ループ回数、トークン消費量、レイテンシ。
3. **2 層実行構成**:
   - **層 1（CI 常時・API キー不要）**: 固定 Blueprint JSON 入力に対するコンパイラ・`hap-validator`・スコアラーの決定論的回帰テスト。
   - **層 2（手動／任意・実 LLM）**: 代表的施主ケース 6〜8 件（総二階・部分二階・狭小・平屋・1F ロック＋2F 改修・矛盾要望等）を実 BYOK プロバイダへ流して上記指標を自動集計するベンチマーク。

### 必須テストケース群
- 通常の間取り生成・部分修正 / 境界値（狭小地・斜線制限等） / 矛盾する要望（「広くしつつ廊下ゼロ・全室独立」等）
- ロック済み要素への変更要求（確実に拒否・代替提案できるか）
- APIタイムアウト・レート制限・不正JSON返却時のフォールバック
- プロンプトインジェクション（備考欄や外部テキスト経由の指示上書き）耐性

### 最小限のトレース（ログ設計）
1回のAI提案ごとに、`run_id`・使用モデル/プロンプト版・ツール呼び出し履歴・Rust整合性検査結果・トークン数・停止理由を記録し、不具合発生時はそのまま回帰テストケース化できるようにする（APIキーや個人特定情報はマスク）。

---

## 7. 段階的実装ロードマップ

[docs/draft.md](../docs/draft.md) のマイルストーンに合わせ、最小構成から段階的に拡張する。

1. **Phase 1（Milestone 1 初期）**: Read専用ツール＋要件ヒアリング＋構造化要件JSON出力（変更は人間が手動反映、または単純生成のみ）。
2. **Phase 2（Milestone 1 完了）**: 差分パッチ生成＋Rust決定論的整合性チェック＋UI差分プレビュー＋人間承認（`WAITING_FOR_APPROVAL`）＋暗号化 Vault・マルチセッション並列実行。
3. **Phase 2.5（Milestone 1.5：品質改善・安全装置正本化）**:
   - `1.5a-1`: `hap-validator` 正本化（`ValidationProfile`・`WALL-*`/`PLAN-*`/`STRUCT` 強化）＋ 3 ステージ非対称 Blueprint コンパイラ ＋ 2 層定量 Evals。
   - `1.5a-2`: 構造化 `AiActivityItem` と VS Code 準拠の折りたたみアクティビティ UI（非ストリーミング先行・永続化ガード）＋ 旧 `plan_layout_steps` 完全整理。
   - `1.5b`: 設計思想 7 軸の左サイドバー `DesignBrief` UI（ワンショットプリセット・承認制更新）＋ 手動トリガー既定の別 AI レビュー機能。
   - `1.5c（008）`: 検証の Hard/Soft 分離＋最良ドラフト救済、Rust Core 共通 `DraftToolEngine`（局所修正ツール群＋フラットツールループ）、および独立ローカル MCP サーバー `hap-mcp`（Mode 1 内蔵 CLI 動的接続 ＋ Mode 2 オプトイン外部 MCP 連携）。
4. **Phase 3（Milestone 2 連携）**: 3D ビューワー用データ同期（`live-scene.json`）・立面/断面図・仕上表・数量表との AI 連携整合。
5. **Phase 4（Milestone 3 以降）**: 施主の好みのセマンティック記憶＋性能計算（構造・省エネ・換気）向け Evals スイート拡充。
