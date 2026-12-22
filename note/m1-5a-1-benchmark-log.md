# Milestone 1.5 Phase 1.5a-1 実 LLM ベンチマーク記録

層 2 実 LLM ベンチマーク（[phase19_evals_live_bench.rs](../crates/hap-ai/tests/phase19_evals_live_bench.rs)）の commit 別実行履歴です。

## 比較サマリー

| Run | Commit | Provider / Model | Thinking | Interval | Pass Rate | Total Time | 主な発見・対応 |
| :---: | :--- | :--- | :---: | :---: | :---: | ---: | :--- |
| 1 | `fab4174` | `gemini` / `gemini-helium` | `medium` | (未実装) | `1/8`* (実質 `0/8`) | 15m 29s | HTTP 503 ×6・120s timeout ×1・`STRUCT-003` 誤検知・`E-06` 誤 PASS を発見 → `4f2d21c` / `cc6dcb2` で修正 |
| 2 | `404519c` | `gemini` / `gemini-4-hydrogen` | `medium` | `0s` | `5/8` (`62.5%`) | 12m 26s | HTTP 503/429 ゼロ。`ZONING-VOLUME` 部分二階誤拒否・`E-05` 旧経路落ち・120s timeout を発見 → `0f19835` で修正 |
| 3 | `0f19835` | `gemini` / `gemini-helium` | `medium` | `0s` | `6/8` (`75.0%`) | 11m 53s | HTTP 503/429/timeout ゼロ。Stage 2/3 入力 tok -30〜40%。`PLAN-003` 個室付属 CL・`FloorOnly` 柱削除/1F 既存 `PLAN-003` を発見 |

---

## Run 1: `fab4174` — `gemini` / `gemini-helium` / `thinking=medium`
- 所要時間: **15m 29s**（`925.56s`）
- 集計: 表記上 `1/8 (12.5%)`（※ `E-06` が HTTP 503 による誤 `PASS` のため実質 `0/8`）

| Case | 判定 | 終了理由 | Calls | Retries | Time (ms) | 主な診断 |
| :--- | :---: | :--- | ---: | ---: | ---: | :--- |
| E-01 | FAIL | `provider_error` | 4 | 2 | 307,216 | Stage 2 で `HTTP 503 UNAVAILABLE` |
| E-02 | FAIL | `provider_error` | 3 | 0 | 797 | `HTTP 503 UNAVAILABLE` |
| E-03 | FAIL | `provider_error` | 3 | 1 | 128,447 | `HTTP 503 UNAVAILABLE` |
| E-04 | FAIL | `provider_error` | 4 | 1 | 352,109 | Stage 2 で 120s タイムアウト |
| E-05 | FAIL | `provider_error` | 3 | 0 | 3,928 | `HTTP 503 UNAVAILABLE` |
| E-06 | PASS※ | `provider_error` | 3 | 0 | 3,316 | `HTTP 503 UNAVAILABLE`（※誤 PASS） |
| E-07 | FAIL | `retry_exhausted` | 6 | 2 | 128,495 | 1F 室内階段の `STRUCT-003` 誤検知 |
| E-08 | FAIL | `provider_error` | 3 | 0 | 1,241 | `HTTP 503 UNAVAILABLE` |

※ 当時の `Calls` には静的コンテキスト読込 3 件を含みます（`cc6dcb2` で実 API 呼出数へ修正）。

---

## Run 2: `404519c` — `gemini` / `gemini-4-hydrogen` / `thinking=medium` / `interval=0s`
- 所要時間: **12m 26s**（`746.35s`）
- 集計: **`5/8 (62.5%)`**（HTTP 503 / 429 は 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | ms | Api (ms) | Wait (ms) | Tok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `provider_error` | 0.00 | 0.0 | 0 | OK | - | 3 | 0 | 136130 | 136129 | 0 | 12651/958 |
| E-02 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 4 | 1 | 115437 | 115435 | 0 | 23599/4713 |
| E-03 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 214005 | 214002 | 0 | 28624/6117 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 14.5 | 0 | OK | 100 | 3 | 0 | 60437 | 60428 | 0 | 17210/1866 |
| E-05 | PASS | `waiting_for_approval` | 0.00 | 17.9 | 2 | OK | 31 | 2 | 1 | 183630 | 183602 | 0 | 28888/15173 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 11301 | 11301 | 0 | 8107/603 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 46 | 1 | 0 | 8545 | 8536 | 0 | 11841/466 |
| E-08 | PASS | `waiting_for_approval` | 1.66 | 10.5 | 4 | OK | 40 | 1 | 0 | 16797 | 16796 | 0 | 12503/813 |

主な診断:
- `E-01`: Stage 3 が 120s タイムアウト
- `E-02`: `ZONING-VOLUME`（2F `9x13` が `6x11` を超過）
- `E-03`: `ZONING-VOLUME`（2F `7x10` が `7x9` を超過）

---

## Run 3: `0f19835` — `gemini` / `gemini-helium` / `thinking=medium` / `interval=0s`
- 所要時間: **11m 53s**（`711.44s`）
- 集計: **`6/8 (75.0%)`**（HTTP 503 / 429 / タイムアウトはすべて 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | ms | Api (ms) | Wait (ms) | Tok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 17.5 | 0 | OK | 58 | 5 | 2 | 224436 | 224419 | 0 | 22406/7562 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 13.8 | 0 | OK | 58 | 4 | 1 | 144928 | 144903 | 0 | 19404/5164 |
| E-03 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 123265 | 123243 | 0 | 22931/6480 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 10.7 | 0 | OK | 100 | 3 | 0 | 62943 | 62937 | 0 | 13639/1898 |
| E-05 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 126658 | 126642 | 0 | 26310/3829 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 10980 | 10980 | 0 | 8019/850 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 1 | 0 | 9351 | 9341 | 0 | 11751/506 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 8786 | 8786 | 0 | 12413/485 |

主な診断:
- `E-03`: `PLAN-003` — 2F 個室付属の `[子ども室1CL, 子ども室2CL]` が `Bedroom` 通過不可制限で孤立誤検知
- `E-05`: `STRUCT-002`（×4）・`PLAN-003` — `FloorOnly` が既存 2F 通し柱を削除し、さらに未変更のロック済み 1F 既存 `PLAN-003` で失敗
