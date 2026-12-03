# `.agents/skills/` 運用ガイド

このディレクトリは、Antigravity（およびスキル対応エージェント）向けの **オンデマンド作業手順書（Skills）** を配置する場所です。

## なぜ Skills に分けるのか（コスト最適化）

Antigravity は **3段階の段階的開示（Progressive Disclosure）** でスキルを読み込みます。

1. **Discovery**: 会話開始時は `SKILL.md` の YAML フロントマター（`name` と `description` のみ）を注入する。
2. **Activation**: タスクが条件に一致した時だけ `SKILL.md` 本文を読み込む。
3. **Execution**: 必要な時だけ `references/` や `scripts/` を読み込む。

そのため、定型作業を [AGENTS.md](../../AGENTS.md) に書かずスキル化することで、**毎ターンの常駐トークンコストを最小化**できます。

## 新しいスキルの作り方

1. `_template/` ディレクトリをコピーし、新しいスキル名（例：`.agents/skills/rust-core-check/`）にします。
2. `SKILL.md.template` を `SKILL.md` にリネームします。
   - **注意**: `_template/SKILL.md.template` のままにしている理由は、未使用テンプレートが Antigravity に毎ターン認識・注入されるのを防ぐためです。
3. `name`（小文字ハイフン区切り）と `description`（**いつ使うか／いつ使わないか** を明確に記述）を埋めます。
4. 長いチェックリストやスキーマ定義は `SKILL.md` に直接書かず、`references/` 配下へ分離して相対リンクで参照します。

## 現在のスキル一覧

- [design-doc-check](./design-doc-check/SKILL.md) : `design-document/` 配下の設計書を作成・レビューする際の整合性チェック手順。
- [git-worktree-pr](./git-worktree-pr/SKILL.md) : `plan/*`・`app/*` ブランチの worktree 作成、細かい commit、UTF-8 安全な push/PR 作成、マージ後クリーンアップ手順。
- [pr-review-workflow](./pr-review-workflow/SKILL.md) : PR レビュー（1か所 Suggestions / 複数か所 修正方針）とレビュー後の修正・返信・Resolved 手順。
