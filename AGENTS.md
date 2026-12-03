# AGENTS.md — house-archi-pilot AI開発ハーネス（正本）

このファイルは全AIエージェント（Antigravity / Codex / Claude Code / Copilot）の**唯一の正本（Single Source of Truth）**である。

## 1. プロジェクト概要

`house-archi-pilot` は、注文住宅の施主がAIと協働し、間取り・図面・概算数量・各種性能シミュレーションを設計・検証できるデスクトップソフト（Win/macOS/Linux）である（詳細: [docs/draft.md](./docs/draft.md)）。

## 2. リポジトリマップ

- `docs/` : 人間向け文書（目次は [README.md](./README.md)）：[draft.md](./docs/draft.md)（企画草案）/ [agent-harness.md](./docs/agent-harness.md)（ハーネス詳細）
- `design-document/` : **直下は基本設計**（例: [in-app-ai-architecture.md](./design-document/in-app-ai-architecture.md)）。**`{xxx_worktree-name}/`（3桁連番 `001_`〜）に詳細設計**を格納し、詳細間の矛盾は新番号を優先、基本設計の変更は人間承認後に直下も更新
- [.agents/skills/README.md](./.agents/skills/README.md) : オンデマンド手順書（Skills）と雛形
- [CLAUDE.md](./CLAUDE.md) / [.github/copilot-instructions.md](./.github/copilot-instructions.md) : 正本リンクスタブ
- **計画中の構成層**: Rust Core / Tauri UI / Godot 等（別プロセス3D）/ `Plugins`

> 編集前に必ず関連コードと最も近いテストを特定して読み、影響範囲を確認すること。

## 3. アーキテクチャ不変条件（Core Invariants）

1. **Core集約（Rust）**: 建築データモデル、図形整合性チェック、性能計算（構造・断熱・換気）、数量集計、AI通信、ファイルI/Oはすべて **Rust** 側に集約する。
2. **薄いUI層（Tauri）**: UI層にはビジネスロジックを持たせない（将来の **Rust GPUI** 等へのUI載せ替えに備えた分離）。
3. **3Dビューワー分離（Godot等）**: 3D内見・日照シミュレーションは別プロセス（別ウィンドウ）として起動し、設計データの更新検知・自動再読み込みで連携する。
4. **プラグイン境界**: 拡張機能はCoreの単一データモデルを参照・追記するのみとし、拡張機能同士で直接データをやり取りしない。
5. **アプリ内AIの安全装置**: 設計変更は「差分プレビュー＋人間承認＋ロック（変更禁止）保護＋Rust側の決定論的整合性チェック」を必須とし、AIによる直接上書きを禁止する。

## 4. AIコーディングハーネス & コスト最適化ルール

### Layer 1: Learn（段階的開示・コンテキスト節約）
- タスクに直接必要なファイルのみを読む。リポジトリ全体や無関係な文書を無差別に読み込まない。
- 詳細手順・ゲート・レビュー基準は、必要時に [docs/agent-harness.md](./docs/agent-harness.md) や `.agents/skills/` をオンデマンドで読む。
- 最小構成（単一エージェント・最小限のツール呼び出しと差分）から始める。並列サブエージェントは独立した調査・作業にのみ限定する。

### Layer 2: Guard（決定論的チェック優先）
- コードやツールで保証できる正確性（フォーマット、Lint、型チェック、単体・結合テスト、スキーマ検証）をモデルの推測に任せない。
- 検証コマンドを実行し結果を確認せずに「完了・成功」を宣言しない。
- 人間の明示的な承認なく、既存テストの削除・弱体化、`skip` タグ追加、Linter無効化、CI/ゲート設定の書き換えを行わない。

### Bounded Loops（有界ループ・コスト制御）
- テストやコマンドの失敗修正は、**同一エラーが2回連続で失敗したらリトライを打ち切る**。
- 打ち切り時は推測で3回目を試さず、生の診断情報（ルールID・ファイル・行番号・エラー出力）を添えて人間にエスカレーションする。
- 完了条件を満たしたら即終了し、依頼されていないリファクタリングや過剰な探索を行わない。

### Layer 3: Review & Human-in-the-Loop
- 報告時は「確認した事実」「推論」「前提」を明確に分離し、読んだファイル・実行した出力にない内容を事実として述べない。
- 不可逆操作（破壊的Git操作、ファイル削除、データスキーマやアーキテクチャの破壊的変更、新規依存パッケージ追加）は実行前に必ず人間の承認を得る。

### 言語・出力スタイル
- ユーザーへの回答・ドキュメントは原則として**日本語で簡潔に**記述する。

## 5. 開発フロー・Git / PR・文字コード運用

- **2段階ブランチ**: 設計は `plan/<topic>`、実装は `app/<topic>` で行う。
- **worktree / PR**: `../house-archi-pilot-wt/<dir>` に worktree を作り、フェーズごとに細かく commit、完了後に push・PR 作成。PR マージ後は `MERGED` 確認＋**人間承認後**に worktree・ブランチを削除（手順: `git-worktree-pr`）。
- **PR レビュー / 修正**: レビューは該当行コメント（1か所は Suggestions、複数か所は修正方針）。修正時は読込→修正→返信→Resolved（手順: `pr-review-workflow`）。
- **文字化け防止**: ファイルは UTF-8（BOMなし）。日本語を含む commit・PR・コメントは CLI 直書き禁止、必ず UTF-8（BOMなし）ファイル経由（`-F` / `--body-file` / `--input`）で渡す。
