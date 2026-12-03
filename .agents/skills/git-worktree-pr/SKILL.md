---
name: git-worktree-pr
description: >-
  設計ブランチ（plan/*）や実装ブランチ（app/*）用の git worktree 作成、フェーズごとの細かい commit、
  UTF-8（BOMなし）ファイル経由での push・PR 作成、PR マージ後の worktree・ブランチ削除を行う時に使用する。
  純粋な設計相談や Git/PR 操作を伴わないコード閲覧のみのタスクでは使用しない。
---

# Git Worktree / Commit / PR 運用（文字化け防止付き）

Windows PowerShell 5.1 環境での CP932 文字化けを防ぎつつ、2段階ブランチ（`plan/<topic>` / `app/<topic>`）と worktree・PR・クリーンアップを安全に実行する手順です。

関連ルール：[AGENTS.md](../../../AGENTS.md)

---

## 0. 文字化け防止の基本ルール（PowerShell 5.1 必須）

- PowerShell 5.1 の `Set-Content -Encoding UTF8` は BOM 付き UTF-8 を出力し、コマンド引数への日本語直書きは CP932 化けの原因になる。
- 日本語を含む commit メッセージ・PR タイトル/本文は、必ず `[System.Text.UTF8Encoding]::new($false)` で **UTF-8（BOMなし）ファイル** に書き出してから渡す。
- PowerShell 5.1 では二重引用符ヒアストリング `@"..."@` 内のバッククォート（例: `` `a `` がベル制御文字に化ける）や `$` が解釈されるため、変数展開不要な commit メッセージ・PR 本文は **単一引用符ヒアストリング `@'...'@`** を使うこと。
- 出力確認前にコンソール出力を UTF-8 に切り替える：
  ```powershell
  [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
  $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
  ```

---

## 1. Worktree 作成（設計 `plan/*` / 実装 `app/*`）

リポジトリ直下の `.worktree/` 配下（`.gitignore` 除外済み）に作成する。

```powershell
# 例: 設計ブランチの場合 plan/<topic>、実装ブランチの場合 app/<topic>
$branch = "app/<topic>"
$wtDir = ".worktree/app-<topic>"
git fetch origin; if ($LASTEXITCODE -ne 0) { throw "fetch failed" }
git worktree add $wtDir -b $branch origin/main
```

- 既存ブランチをチェックアウトする場合は `-b $branch` を外し `git worktree add $wtDir $branch` を使用する。

---

## 2. フェーズごとの細かい Commit（UTF-8 ファイル経由）

作業の区切り（スキーマ追加、コア実装、テスト追加など）ごとに細かくコミットする。

```powershell
$msgPath = [System.IO.Path]::GetTempFileName()
$msg = @'
feat: コアデータモデルの基本構造を追加

- 部屋・壁・建具の型定義を追加
'@
[System.IO.File]::WriteAllText($msgPath, $msg, [System.Text.UTF8Encoding]::new($false))
git add -A; git commit -F $msgPath
$code = $LASTEXITCODE
Remove-Item $msgPath -Force -ErrorAction SilentlyContinue
if ($code -ne 0) { throw "commit failed" }
```

---

## 3. Push & PR 作成（文字化け検証付き）

全作業・全検証が完了したら push し、`--body-file` で PR を作成する。

```powershell
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)

git push -u origin HEAD; if ($LASTEXITCODE -ne 0) { throw "push failed" }

$bodyPath = [System.IO.Path]::GetTempFileName()
$body = @'
## 概要
- 変更内容の要約

## 検証結果
- 実行したコマンドと結果
'@
[System.IO.File]::WriteAllText($bodyPath, $body, [System.Text.UTF8Encoding]::new($false))
gh pr create --title "feat: <PRタイトル>" --body-file $bodyPath
$code = $LASTEXITCODE
Remove-Item $bodyPath -Force -ErrorAction SilentlyContinue
if ($code -ne 0) { throw "pr create failed" }

# 文字化けしていないか表示して確認
gh pr view --json title,body,url
```

- **注意**: PowerShell の引数解釈環境によって `--title` の日本語が化ける恐れがある場合は、作成直後に `gh pr view --json title` を確認し、化けていれば `gh api repos/{owner}/{repo}/pulls/<pr_number> --method PATCH --input <utf8_json>` で修正する。

---

## 3.5. 人間レビュー待機（PR マージは人間の作業）

- `commit`・`push`・PR 作成・CI 確認（`gh pr checks`）までは AI が進めてよい。
- **PR のマージは人間が行う作業**であり、AI は `gh pr merge` やマージ API を実行しない（事前計画の承認はマージ承認を含まない）。
- PR URL と CI 結果を報告して停止し、人間のレビュー・マージを待つ。

---

## 4. マージ後の Worktree・ブランチ削除（承認必須）

1. PR がマージ済みであることを決定論的に確認する：
   ```powershell
   gh pr view <PR番号> --json state,mergedAt
   ```
   `state` が `"MERGED"` でない場合は削除しない。
2. [AGENTS.md](../../../AGENTS.md) の不可逆操作ルールに従い、**削除対象（worktree パス・ローカル/リモートブランチ名）を明示して人間の承認を得る**。
3. 承認後にクリーンアップを実行し、状態を確認する（Squash マージ済みブランチで `git branch -d` が未マージ警告を出す場合は、`MERGED` 確認＋人間承認済みであることを前提に `git branch -D "<branch>"` を使用する）：
   ```powershell
   git worktree remove ".worktree/<dir>"
   git branch -d "<branch>"
   git worktree prune
   git fetch --prune
   git worktree list; git branch -a
   ```
