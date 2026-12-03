# AGENTS.md — house-archi-pilot AI開発ハーネス（正本）

このファイルは全AIエージェント（Antigravity / Codex / Claude Code / Copilot）の**唯一の正本（Single Source of Truth）**である。

## 1. プロジェクト概要・構成

- **概要**: AI協働の注文住宅設計デスクトップソフト（Win/macOS/Linux）。詳細は [docs/draft.md](./docs/draft.md)。
- **主要スタック**: Rust（Coreロジック）/ Tauri（UI層、将来GPUI移行予定）/ Godot等（別プロセス3D）/ `Plugins`
- **人間向け文書（`docs/`）**: 目次は [README.md](./README.md) に集約（[draft.md](./docs/draft.md) / [agent-harness.md](./docs/agent-harness.md)）
- **設計文書（`design-document/`）**:
  - 直下は**基本設計**（例: [in-app-ai-architecture.md](./design-document/in-app-ai-architecture.md)）
  - `{xxx_worktree-name}/`（3桁連番 `001_`〜）に**詳細設計**を格納（詳細間の矛盾は新番号優先、基本設計の変更時は人間承認後に直下も更新）
- **連携ファイル**: [.agents/skills/README.md](./.agents/skills/README.md)（Skills）/ [CLAUDE.md](./CLAUDE.md) / [.github/copilot-instructions.md](./.github/copilot-instructions.md)

## 2. トークン節約・探索制限ルール

- **読み込み除外対象**: `target/`、`node_modules/`、`dist/`、`build/`、`.godot/`、`.worktree/`、ロックファイル（`Cargo.lock` / `package-lock.json` 等）、バイナリ・画像・3Dアセットは検索・閲覧しない。
- **部分読み込み・段階的開示**:
  - ファイル全体や無関係な文書を読まず、必要な関数・行範囲と最も近いテストのみ確認する。
  - 詳細手順・ゲート基準・レビュー基準は [docs/agent-harness.md](./docs/agent-harness.md) や `.agents/skills/` をオンデマンドで読む。
- **最小構成・出力の簡潔化**:
  - 単一エージェント・最小差分から始め、独立作業のみ並列化する。
  - 原則日本語で、挨拶や長い前置き・過度な解説を省き、結論と変更要点（事実・推論・前提を分離）のみ簡潔に報告する。

## 3. 手戻り防止・コマンド実行・検証ルール

- **事前合意**: **3ファイル以上にまたがる変更**、設計/データスキーマの破壊的変更、不可逆操作（破壊的Git操作・ファイル削除・新規依存追加）の前は、短い計画を提示して人間承認を得る。
- **重いコマンドの制限**: 全体テストやフルビルド等の重いコマンドは自己判断で連続実行せず、必要なタイミングのみ実行するか人間に確認する。
- **決定論的検証**:
  - 実測コマンド結果の確認なしに完了を宣言しない。
  - 人間の承認なく既存テストの削除・弱体化、`skip` タグ追加、Linter無効化、CI/ゲート設定の書き換えを行わない。
- **有界ループ**:
  - 同一エラーが**2回連続で失敗したらリトライを打ち切り**、生診断情報（ルールID・ファイル・行番号・エラー出力）を添えてエスカレーションする。
  - 完了条件を満たしたら即終了し、依頼外のリファクタリングを行わない。

## 4. プロジェクト固有の絶対ルール（Core Invariants）

1. **Core集約（Rust）＋薄いUI（Tauri）**:
   - データモデル、図形整合性チェック、構造/断熱/換気計算、数量集計、AI通信、ファイルI/Oはすべて **Rust Core** に集約する。
   - UI層（Tauri）には業務ロジックを持たせない（将来の **Rust GPUI** 載せ替えに備えた分離）。
2. **3D・プラグイン境界**:
   - 3Dビューワー（Godot等）は別プロセスで起動し、設計データの更新検知・自動再読み込みで連携する。
   - プラグインは Core の単一データモデルを参照・追記するのみとし、プラグイン間の直接通信を禁止する。
3. **アプリ内AIの安全装置**:
   - 設計変更は「差分プレビュー＋人間承認＋ロック（変更禁止）保護＋Rust側の決定論的整合性チェック」を必須とし、直接上書きを禁止する。

## 5. 開発フロー・Git / PR・文字コード運用

- **2段階ブランチ**: 設計は `plan/<topic>`、実装は `app/<topic>` で行う。
- **worktree / PR**: `.worktree/<dir>` に worktree を作り、フェーズごとに細かく commit、完了後に push・PR 作成・CI 確認まで進めて停止する。**PR マージは人間が行う作業**とし、AI はマージを実行しない（事前計画の承認はマージ承認を含まない）。PR マージ後は `MERGED` 確認＋**人間承認後**に worktree・ブランチを削除（手順: `git-worktree-pr`）。
- **PR レビュー / 修正**: レビューは該当行コメント（1か所は Suggestions、複数か所は修正方針）。修正時は読込→修正→返信→Resolved（手順: `pr-review-workflow`）。
- **文字化け防止**: ファイルは UTF-8（BOMなし）。日本語を含む commit・PR・コメントは CLI 直書き禁止、必ず UTF-8（BOMなし）ファイル経由（`-F` / `--body-file` / `--input`）で渡す。
