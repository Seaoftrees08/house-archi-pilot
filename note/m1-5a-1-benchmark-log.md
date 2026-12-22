# Milestone 1.5 Phase 1.5a-1 実 LLM ベンチマーク記録

層 2 実 LLM ベンチマーク（[phase19_evals_live_bench.rs](../crates/hap-ai/tests/phase19_evals_live_bench.rs)）の commit 別実行履歴です（書式: [benchmark-log-tenplate.md](./benchmark-log-tenplate.md)）。

## 比較サマリー

| Run | Commit | Provider / Model | Thinking | Interval | Parallel | Pass Rate | Total Time | 主な発見・対応 |
| :---: | :--- | :--- | :---: | :---: | :---: | :---: | ---: | :--- |
| 1 | `fab4174` | `gemini` / `gemini-helium` | `medium` | (未実装) | `false` | `1/8`* (実質 `0/8`) | 15m 29s | HTTP 503 ×6・120s timeout ×1・`STRUCT-003` 誤検知・`E-06` 誤 PASS → `4f2d21c` / `cc6dcb2` で修正 |
| 2 | `404519c` | `gemini` / `gemini-4-hydrogen` | `medium` | `0s` | `false` | `5/8` (`62.5%`) | 12m 26s | HTTP 503/429 ゼロ。`ZONING-VOLUME` 部分二階誤拒否・`E-05` 旧経路落ち・120s timeout → `0f19835` で修正 |
| 3 | `0f19835` | `gemini` / `gemini-helium` | `medium` | `0s` | `false` | `6/8` (`75.0%`) | 11m 53s | HTTP 503/429/timeout ゼロ。Stage 2/3 入力 tok -30〜40%。`PLAN-003` 個室付属 CL・`FloorOnly` 柱削除/1F 既存 `PLAN-003` → `2e2be1b` で修正 |
| 4 | `2e2be1b` | `gemini` / `gemini-helium` | `medium` | `0s` | `true` | **`7/8` (`87.5%`)** | **2m 51s** | **4.2 倍高速化**・HTTP 503/429/timeout ゼロ。`E-01`/`E-03`/`E-04` 一発合格。`E-05` Stage 2 `ZONING-UNDERFLOOR`（ロック済み 1F `10x8=80 < 84`）→ `21722d1` で修正 |
| 5 | `21722d1` | `gemini` / `gemini-helium` | `medium` | `0s` | `true` | **`8/8` (`100.0%`)** | **1m 50s** | **全 8 ケース合格（100%）**・HTTP 503/429/timeout ゼロ。`E-05` も一発合格（`retries=0`, `Lock=OK`）。`E-01`〜`E-05` すべて `Void=0.00m²`・廊下率 `<=17.9%` |

---

## Run 1 (`fab4174`)
### 条件
- commit HEAD: `fab4174`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `(未実装)`
- parallel: `false`

### 結果
- 所要時間: **15m 29s**（`925.56s`）
- 集計: 表記上 `1/8 (12.5%)`（※ `E-06` が HTTP 503 による誤 `PASS` のため実質 `0/8`、HTTP 503: 6 件 / タイムアウト: 1 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | ms | Api (ms) | Wait (ms) | Tok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `provider_error` | - | - | - | OK | - | 4 | 2 | 307216 | - | - | - |
| E-02 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 797 | - | - | - |
| E-03 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 1 | 128447 | - | - | - |
| E-04 | FAIL | `provider_error` | - | - | - | OK | - | 4 | 1 | 352109 | - | - | - |
| E-05 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 3928 | - | - | - |
| E-06 | PASS※ | `provider_error` | - | - | - | OK | - | 3 | 0 | 3316 | - | - | - |
| E-07 | FAIL | `retry_exhausted` | - | - | - | OK | - | 6 | 2 | 128495 | - | - | - |
| E-08 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 1241 | - | - | - |

#### 主な診断・所見
- `E-01`〜`E-06` / `E-08`: Google 側の `HTTP 503 UNAVAILABLE`（`E-04` は 120s タイムアウト）。`E-06` は誤 `PASS` 判定バグ（`4f2d21c` で修正）。
- `E-07`: 1F 室内階段の `STRUCT-003` 誤検知（`4f2d21c` で修正）。
- ※ 当時の `Calls` には静的コンテキスト読込 3 件を含み、`Api` / `Wait` / `Tok` 列は未計測（`cc6dcb2` で追加・実 API 呼出数へ修正）。

---

## Run 2 (`404519c`)
### 条件
- commit HEAD: `404519c`
- AI Model: `gemini/gemini-4-hydrogen`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `false`

### 結果
- 所要時間: **12m 26s**（`746.35s`）
- 集計: **`5/8 (62.5%)`**（HTTP 503 / 429: 0 件、タイムアウト: 1 件）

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

#### 主な診断・所見
- `E-01`: Stage 3 が 120s タイムアウト（`0f19835` で既定 180s へ延長）。
- `E-02` / `E-03`: `ZONING-VOLUME` — 全体グリッドと各階上限を比較する誤拒否（2F `9x13 > 6x11`, `7x10 > 7x9`、`0f19835` で実占有スパン判定へ修正）。
- `E-05`: Router が旧経路 `propose_layout_patch` を選択し `183.6s` / `15,173 out tok` を消費（`0f19835` で誘導改善）。

---

## Run 3 (`0f19835`)
### 条件
- commit HEAD: `0f19835`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `false`

### 結果
- 所要時間: **11m 53s**（`711.44s`）
- 集計: **`6/8 (75.0%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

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

#### 主な診断・所見
- `E-01` / `E-02`: `ZONING-VOLUME` 解消・タイムアウト延長により通過。Stage 2/3 入力トークンが前回比 -30〜40%。
- `E-03`: `PLAN-003` — 2F 個室付属の `[子ども室1CL, 子ども室2CL]` が `Bedroom` 通過不可制限で孤立誤検知（`2e2be1b` で修正）。
- `E-05`: `STRUCT-002`（×4）・`PLAN-003` — `FloorOnly` が既存 2F 通し柱を削除し、さらに未変更のロック済み 1F 既存 `PLAN-003` で失敗（`2e2be1b` で修正）。

---

## Run 4 (`2e2be1b`)
### 条件
- commit HEAD: `2e2be1b`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **2m 51s**（`171.37s` — Run 3 の `11m 53s` 比 **4.2 倍高速化**）
- 集計: **`7/8 (87.5%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | ms | Api (ms) | Wait (ms) | Tok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 20.0 | 0 | OK | 46 | 3 | 0 | 73955 | 73944 | 0 | 14671/3304 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 17.3 | 0 | OK | 51 | 5 | 2 | 171341 | 171323 | 0 | 23472/7248 |
| E-03 | PASS | `waiting_for_approval` | 0.00 | 15.2 | 0 | OK | 78 | 3 | 0 | 62882 | 62872 | 0 | 14520/2931 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 8.3 | 0 | OK | 100 | 3 | 0 | 68921 | 68915 | 0 | 13705/2045 |
| E-05 | FAIL | `zoning_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 3 | 1 | 25681 | 25679 | 0 | 17961/1281 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 13529 | 13529 | 0 | 8018/753 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 46 | 1 | 0 | 10633 | 10625 | 0 | 11751/521 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 12512 | 12512 | 0 | 12413/556 |

#### 主な診断・所見
- `E-03`: `PLAN-003` 修正が一発で有効（`retries=0`、`Score=78`、`62.9s`）。
- `E-05`: `ZONING-UNDERFLOOR` — ロック済み 1F（`10x8=80` マス固定）に対して Stage 1 が所要室 `84` マスを算出したため、変更不能な 1F を Stage 2 検証が拒否して停止（設計上の境界バグ、`21722d1` で修正）。

---

## Run 5 (`21722d1`)
### 条件
- commit HEAD: `21722d1`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **1m 50s**（`110.41s` — Run 3 の `11m 53s` 比 **6.4 倍高速化**）
- 集計: **`8/8 (100.0%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | ms | Api (ms) | Wait (ms) | Tok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 17.1 | 0 | OK | 61 | 3 | 0 | 93996 | 93983 | 0 | 14660/3316 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 11.1 | 0 | OK | 67 | 4 | 1 | 110379 | 110368 | 0 | 19112/5177 |
| E-03 | PASS | `waiting_for_approval` | 0.00 | 17.9 | 0 | OK | 67 | 3 | 0 | 54564 | 54557 | 0 | 14156/2965 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 11.4 | 0 | OK | 96 | 3 | 0 | 62214 | 62208 | 0 | 13588/1858 |
| E-05 | PASS | `waiting_for_approval` | 0.00 | 15.4 | 2 | OK | 38 | 3 | 0 | 60396 | 60385 | 0 | 18974/1996 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 11477 | 11477 | 0 | 8018/832 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 2 | 1 | 18099 | 18089 | 0 | 23541/1003 |
| E-08 | PASS | `waiting_for_approval` | 1.66 | 10.5 | 4 | OK | 40 | 1 | 0 | 14440 | 14439 | 0 | 12413/867 |

#### 主な診断・所見
- **全 8 ケース合格（`8/8 = 100.0%`）**、6/8 ケースが一発合格（`retries=0`）、全ケースでロック非改変 `100%`。
- 新規設計 `E-01`〜`E-04` はすべて `Void = 0.00m²`・`Unreach = 0`・廊下率 `11.1〜17.9%`（目標 `<= 20.0%` 以内）・平均スコア `72.8`。
- `E-05`（1F ロック＋2F 再設計）は `retries=0`・`60.4s` で通過（`Unreach=2` / `Score=38` は既存ロック済み 1F `sample_two_story_house()` 由来）。
- `E-07` / `E-08` の `Void` / `Unreach` も同じく既存 fixture 由来で、部分修正およびロック保護自体は正常通過。
