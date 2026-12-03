---
name: pr-review-workflow
description: >-
  Pull Request のレビュー（該当行コメント・1か所修正の Suggestions・複数か所修正の修正方針コメント）や、
  レビュー指摘後の修正対応（コメント読込・コード修正・返信・Resolved 化）を行う時に使用する。
  PR レビューや指摘対応に関係しない通常実装・設計質問では使用しない。
---

# PR レビュー・指摘修正ワークフロー

GitHub PR に対するインラインレビュー（Suggestions / 修正方針）と、指摘対応後の返信・Resolved 化を文字化けなく実行する手順です。

関連ルール：[AGENTS.md](../../../AGENTS.md)

---

## 0. 共通ルール（文字化け防止）

- PowerShell 5.1 で `gh api` へ日本語を送る際は、**必ず UTF-8（BOMなし）の JSON ファイルを作成し `--input <path>` で渡す**（コマンドライン引数へ日本語 JSON を直書きしない）。
- コンソール入出力も UTF-8 に揃える：
  ```powershell
  [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
  $OutputEncoding = [System.Text.UTF8Encoding]::new($false)
  ```

---

## 1. レビューを依頼された時（Review Mode）

### 手順
1. PR 情報と diff を取得し、設計不変条件・仕様・バグ・テスト漏れの観点で確認する：
   ```powershell
   gh pr view <PR番号> --json number,title,headRefOid,baseRefName,headRefName
   gh pr diff <PR番号>
   ```
2. 該当箇所ごとに指摘の種類を判定する：
   - **修正箇所が 1 か所（PR diff 内の行に収まる単一変更）** → **`suggestion` ブロック付きインラインコメント**
   - **修正箇所が複数か所に跨る（設計変更・複数ファイル/複数箇所連動）** → **修正方針コメント**（どの箇所をどう直すか・根拠を明記）
3. `gh api` でレビューコメントを投稿する（UTF-8 JSON ファイル経由）：

````powershell
$payloadPath = [System.IO.Path]::GetTempFileName()
$payload = @{
  commit_id = "<headRefOid>"
  event     = "COMMENT"
  body      = "レビューサマリ（総評）"
  comments  = @(
    @{
      path = "src/example.rs"
      line = 42
      side = "RIGHT"
      body = @"
単一箇所の修正提案です。
```suggestion
let fixed_code = true;
```
"@
    }
  )
} | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($payloadPath, $payload, [System.Text.UTF8Encoding]::new($false))
gh api "repos/{owner}/{repo}/pulls/<PR番号>/reviews" --method POST --input $payloadPath
$code = $LASTEXITCODE
Remove-Item $payloadPath -Force -ErrorAction SilentlyContinue
if ($code -ne 0) { throw "review post failed" }
````

   - **注意**: `suggestion` ブロックは PR の diff 内に含まれる行（`side = "RIGHT"` の有効行）にのみ付けられる。diff 外の行や複数ファイル跨ぎは通常の修正方針コメントとする。

---

## 2. レビュー後の修正を依頼された時（Review-Fix Mode）

### 手順
1. **未解決のレビュースレッド一覧を取得**（GraphQL で `threadId` と各コメントの `databaseId`・本文を取得）：

```powershell
$query = @'
query($owner:String!, $repo:String!, $pr:Int!) {
  repository(owner:$owner, name:$repo) {
    pullRequest(number:$pr) {
      reviewThreads(first:50) {
        nodes {
          id
          isResolved
          path
          line
          comments(first:20) {
            nodes {
              databaseId
              author { login }
              body
            }
          }
        }
      }
    }
  }
}
'@
gh api graphql -f query=$query -f owner="<owner>" -f repo="<repo>" -F pr=<PR番号>
```
2. 未解決（`isResolved: false`）の指摘をすべて読み、該当コードを修正し、検証コマンド（テスト・Lint等）を実行して通過を確認する。
3. 修正内容を commit & push する（`git-worktree-pr` スキルの UTF-8 手順に従う）。
4. **対応した各コメントへ返信**する（UTF-8 JSON ファイル経由）：
   ```powershell
   $replyPath = [System.IO.Path]::GetTempFileName()
   $replyJson = @{ body = "指摘に沿って修正しました（コミット: <short_sha>）。" } | ConvertTo-Json
   [System.IO.File]::WriteAllText($replyPath, $replyJson, [System.Text.UTF8Encoding]::new($false))
   gh api "repos/{owner}/{repo}/pulls/<PR番号>/comments/<databaseId>/replies" --method POST --input $replyPath
   $code = $LASTEXITCODE
   Remove-Item $replyPath -Force -ErrorAction SilentlyContinue
   if ($code -ne 0) { throw "reply failed" }
   ```
5. **対応完了したスレッドを Resolved にする**：

```powershell
$mutation = @'
mutation($threadId:ID!) {
  resolveReviewThread(input:{threadId:$threadId}) {
    thread { id isResolved }
  }
}
'@
gh api graphql -f query=$mutation -f threadId="<threadId>"
```
6. 再度スレッド一覧を取得し、対象スレッドがすべて `isResolved: true` であること・返信に文字化けがないことを確認して報告する。
