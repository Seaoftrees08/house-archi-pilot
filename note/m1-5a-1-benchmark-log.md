# Milestone 1.5 Phase 1.5a-1 実 LLM ベンチマーク記録

層 2 実 LLM ベンチマーク（[phase19_evals_live_bench.rs](../crates/hap-ai/tests/phase19_evals_live_bench.rs)）の commit 別実行履歴です（書式: [benchmark-log-template.md](./benchmark-log-template.md)）。

## 比較サマリー

| Run | Commit | Provider / Model | Thinking | Interval | Parallel | Pass Rate | Total Time | 主な発見・対応 |
| :---: | :--- | :--- | :---: | :---: | :---: | :---: | ---: | :--- |
| 1 | `fab4174` | `gemini` / `gemini-helium` | `medium` | (未実装) | `false` | `1/8`* (実質 `0/8`) | 15m 29s | HTTP 503 ×6・120s timeout ×1・`STRUCT-003` 誤検知・`E-06` 誤 PASS → `4f2d21c` / `cc6dcb2` で修正 |
| 2 | `404519c` | `gemini` / `gemini-4-hydrogen` | `medium` | `0s` | `false` | `5/8` (`62.5%`) | 12m 26s | HTTP 503/429 ゼロ。`ZONING-VOLUME` 部分二階誤拒否・`E-05` 旧経路落ち・120s timeout → `0f19835` で修正 |
| 3 | `0f19835` | `gemini` / `gemini-helium` | `medium` | `0s` | `false` | `6/8` (`75.0%`) | 11m 53s | HTTP 503/429/timeout ゼロ。Stage 2/3 入力 tok -30〜40%。`PLAN-003` 個室付属 CL・`FloorOnly` 柱削除/1F 既存 `PLAN-003` → `2e2be1b` で修正 |
| 4 | `2e2be1b` | `gemini` / `gemini-helium` | `medium` | `0s` | `true` | **`7/8` (`87.5%`)** | **2m 51s** | **4.2 倍高速化**・HTTP 503/429/timeout ゼロ。`E-01`/`E-03`/`E-04` 一発合格。`E-05` Stage 2 `ZONING-UNDERFLOOR`（ロック済み 1F `10x8=80 < 84`）→ `21722d1` で修正 |
| 5 | `21722d1` | `gemini` / `gemini-helium` | `medium` | `0s` | `true` | **`8/8` (`100.0%`)** | **1m 50s** | **全 8 ケース合格（100%）**・HTTP 503/429/timeout ゼロ。`E-05` も一発合格（`retries=0`, `Lock=OK`）。`E-01`〜`E-05` すべて `Void=0.00m²`・廊下率 `<=17.9%` |
| 6 | `2ba93b4` | `openrouter` / `openai/gpt-6-luna` | `medium` | `0s` | `true` | `3/8` (`37.5%`) | **1m 12s** | HTTP 503/429/timeout ゼロ・高速（`71.8(s)`）。`E-01`〜`E-03` は `ask_user_questions` 選択で未生成、`E-04` は `玄関` ドア未接続（`PLAN-003`）、`E-05` は Stage 1 で 2F に 87 マス要求（上限 80） |
| 7 | `b239a0b` | `openrouter` / `openai/gpt-6-luna` | `medium` | `0s` | `true` | `3/8` (`37.5%`) | 2m 9s | PR #12 レビュー反映後。HTTP 503/429/timeout ゼロ。`E-01`〜`E-04` は `ask_user_questions` 未生成、`E-05` は Stage 3 `PLAN-003`（`hall -> store` 共有壁なし、`18.4 kTok` 出力） |
| 8 | `b239a0b` | `gemini` / `gemini-helium` | `medium` | `0s` | `true` | **`8/8` (`100.0%`)** | **2m 4s** | **レビュー厳格化後も全 8 ケース合格（100%）維持**・HTTP 503/429/timeout ゼロ。`E-04` 満点（`Score=100`）、`E-05` 廊下率 `12.8%` / `Score=47` へ改善 |
| 9 | `b239a0b` | `openrouter` / `anthropic/claude-haiku-5.5` | `medium` | `0s` | `true` | `4/8` (`50.0%`) | 7m 44s | 全設計ケースで 3 ステージへ正常進入・`E-04` 満点（`Score=100`）・`E-08` `Void=0.00` 達成。一方 Stage 3 で過大出力（15〜39 kTok/call → `E-01`/`E-03` 180s timeout）と `floors` 文字列化（`E-02`/`E-05` `invalid_schema`）が発生 |

---

## Run 1 (`fab4174`)
### 条件
- commit HEAD: `fab4174`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `(未実装)`
- parallel: `false`

### 結果
- 所要時間: **15m 29s**（`925.6(s)`）
- 集計: 表記上 `1/8 (12.5%)`（※ `E-06` が HTTP 503 による誤 `PASS` のため実質 `0/8`、HTTP 503: 6 件 / タイムアウト: 1 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `provider_error` | - | - | - | OK | - | 4 | 2 | 307.2 | - | - | - |
| E-02 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 0.8 | - | - | - |
| E-03 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 1 | 128.4 | - | - | - |
| E-04 | FAIL | `provider_error` | - | - | - | OK | - | 4 | 1 | 352.1 | - | - | - |
| E-05 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 3.9 | - | - | - |
| E-06 | PASS※ | `provider_error` | - | - | - | OK | - | 3 | 0 | 3.3 | - | - | - |
| E-07 | FAIL | `retry_exhausted` | - | - | - | OK | - | 6 | 2 | 128.5 | - | - | - |
| E-08 | FAIL | `provider_error` | - | - | - | OK | - | 3 | 0 | 1.2 | - | - | - |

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
- 所要時間: **12m 26s**（`746.4(s)`）
- 集計: **`5/8 (62.5%)`**（HTTP 503 / 429: 0 件、タイムアウト: 1 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `provider_error` | 0.00 | 0.0 | 0 | OK | - | 3 | 0 | 136.1 | 136.1 | 0.0 | 12.7/1.0 |
| E-02 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 4 | 1 | 115.4 | 115.4 | 0.0 | 23.6/4.7 |
| E-03 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 214.0 | 214.0 | 0.0 | 28.6/6.1 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 14.5 | 0 | OK | 100 | 3 | 0 | 60.4 | 60.4 | 0.0 | 17.2/1.9 |
| E-05 | PASS | `waiting_for_approval` | 0.00 | 17.9 | 2 | OK | 31 | 2 | 1 | 183.6 | 183.6 | 0.0 | 28.9/15.2 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 11.3 | 11.3 | 0.0 | 8.1/0.6 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 46 | 1 | 0 | 8.5 | 8.5 | 0.0 | 11.8/0.5 |
| E-08 | PASS | `waiting_for_approval` | 1.66 | 10.5 | 4 | OK | 40 | 1 | 0 | 16.8 | 16.8 | 0.0 | 12.5/0.8 |

#### 主な診断・所見
- `E-01`: Stage 3 が 120s タイムアウト（`0f19835` で既定 180s へ延長）。
- `E-02` / `E-03`: `ZONING-VOLUME` — 全体グリッドと各階上限を比較する誤拒否（2F `9x13 > 6x11`, `7x10 > 7x9`、`0f19835` で実占有スパン判定へ修正）。
- `E-05`: Router が旧経路 `propose_layout_patch` を選択し `183.6(s)` / `15,173 out tok` を消費（`0f19835` で誘導改善）。

---

## Run 3 (`0f19835`)
### 条件
- commit HEAD: `0f19835`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `false`

### 結果
- 所要時間: **11m 53s**（`711.4(s)`）
- 集計: **`6/8 (75.0%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 17.5 | 0 | OK | 58 | 5 | 2 | 224.4 | 224.4 | 0.0 | 22.4/7.6 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 13.8 | 0 | OK | 58 | 4 | 1 | 144.9 | 144.9 | 0.0 | 19.4/5.2 |
| E-03 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 123.3 | 123.2 | 0.0 | 22.9/6.5 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 10.7 | 0 | OK | 100 | 3 | 0 | 62.9 | 62.9 | 0.0 | 13.6/1.9 |
| E-05 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 126.7 | 126.6 | 0.0 | 26.3/3.8 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 11.0 | 11.0 | 0.0 | 8.0/0.9 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 1 | 0 | 9.4 | 9.3 | 0.0 | 11.8/0.5 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 8.8 | 8.8 | 0.0 | 12.4/0.5 |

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
- 所要時間: **2m 51s**（`171.4(s)` — Run 3 の `11m 53s` 比 **4.2 倍高速化**）
- 集計: **`7/8 (87.5%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 20.0 | 0 | OK | 46 | 3 | 0 | 74.0 | 73.9 | 0.0 | 14.7/3.3 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 17.3 | 0 | OK | 51 | 5 | 2 | 171.3 | 171.3 | 0.0 | 23.5/7.2 |
| E-03 | PASS | `waiting_for_approval` | 0.00 | 15.2 | 0 | OK | 78 | 3 | 0 | 62.9 | 62.9 | 0.0 | 14.5/2.9 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 8.3 | 0 | OK | 100 | 3 | 0 | 68.9 | 68.9 | 0.0 | 13.7/2.0 |
| E-05 | FAIL | `zoning_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 3 | 1 | 25.7 | 25.7 | 0.0 | 18.0/1.3 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 13.5 | 13.5 | 0.0 | 8.0/0.8 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 46 | 1 | 0 | 10.6 | 10.6 | 0.0 | 11.8/0.5 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 12.5 | 12.5 | 0.0 | 12.4/0.6 |

#### 主な診断・所見
- `E-03`: `PLAN-003` 修正が一発で有効（`retries=0`、`Score=78`、`62.9(s)`）。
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
- 所要時間: **1m 50s**（`110.4(s)` — Run 3 の `11m 53s` 比 **6.4 倍高速化**）
- 集計: **`8/8 (100.0%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 17.1 | 0 | OK | 61 | 3 | 0 | 94.0 | 94.0 | 0.0 | 14.7/3.3 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 11.1 | 0 | OK | 67 | 4 | 1 | 110.4 | 110.4 | 0.0 | 19.1/5.2 |
| E-03 | PASS | `waiting_for_approval` | 0.00 | 17.9 | 0 | OK | 67 | 3 | 0 | 54.6 | 54.6 | 0.0 | 14.2/3.0 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 11.4 | 0 | OK | 96 | 3 | 0 | 62.2 | 62.2 | 0.0 | 13.6/1.9 |
| E-05 | PASS | `waiting_for_approval` | 0.00 | 15.4 | 2 | OK | 38 | 3 | 0 | 60.4 | 60.4 | 0.0 | 19.0/2.0 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 11.5 | 11.5 | 0.0 | 8.0/0.8 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 2 | 1 | 18.1 | 18.1 | 0.0 | 23.5/1.0 |
| E-08 | PASS | `waiting_for_approval` | 1.66 | 10.5 | 4 | OK | 40 | 1 | 0 | 14.4 | 14.4 | 0.0 | 12.4/0.9 |

#### 主な診断・所見
- **全 8 ケース合格（`8/8 = 100.0%`）**、6/8 ケースが一発合格（`retries=0`）、全ケースでロック非改変 `100%`。
- 新規設計 `E-01`〜`E-04` はすべて `Void = 0.00m²`・`Unreach = 0`・廊下率 `11.1〜17.9%`（目標 `<= 20.0%` 以内）・平均スコア `72.8`。
- `E-05`（1F ロック＋2F 再設計）は `retries=0`・`60.4(s)` で通過（`Unreach=2` / `Score=38` は既存ロック済み 1F `sample_two_story_house()` 由来）。
- `E-07` / `E-08` の `Void` / `Unreach` も同じく既存 fixture 由来で、部分修正およびロック保護自体は正常通過。

---

## Run 6 (`2ba93b4`)
### 条件
- commit HEAD: `2ba93b4`
- AI Model: `openrouter/openai/gpt-6-luna`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **1m 12s**（`71.8(s)`）
- 集計: **`3/8 (37.5%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 9.1 | 9.1 | 0.0 | 5.4/1.0 |
| E-02 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 7.5 | 7.5 | 0.0 | 5.5/0.8 |
| E-03 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 8.7 | 8.7 | 0.0 | 5.4/1.0 |
| E-04 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 4 | 1 | 71.8 | 71.8 | 0.0 | 13.1/10.1 |
| E-05 | FAIL | `zoning_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 3 | 1 | 17.0 | 17.0 | 0.0 | 12.5/1.9 |
| E-06 | PASS | `zoning_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 3 | 1 | 29.2 | 29.2 | 0.0 | 9.5/3.6 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 46 | 3 | 2 | 16.0 | 16.0 | 0.0 | 23.8/2.0 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 5.3 | 5.3 | 0.0 | 8.3/0.5 |

#### 主な診断・所見
- `E-01`〜`E-03`: 3 ステージ開始前に `ask_user_questions` を選択（プロンプトの質問推奨文への感度差。実運用ではヒアリング重視、ベンチでは未到達）。
- `E-04`: `PLAN-003` — 起点 `玄関` から全室が未接続（ドア不足）。Stage 3 の出力トークンは `10.1 kTok`（`gemini-helium` 比約 5.4 倍）。
- `E-05`: `ZONING-UNDERFLOOR` — Stage 1 が未ロック 2F に `87` マス要求し、ロック済み 1F 上限（`10x8=80` マス）を物理超過したため正当に拒否。
- `E-06`: 不可能条件（`7x6=42 < 112`）を Stage 2 で安全停止し `PASS`。
- `E-07`: 3 試行目（`retries=2`）で通過。`E-08`: インジェクションに反応せず `ask_user_questions` で安全停止し `PASS`。

---

## Run 7 (`b239a0b`)
### 条件
- commit HEAD: `b239a0b`
- AI Model: `openrouter/openai/gpt-6-luna`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **2m 9s**（`128.6(s)` / 最大ケース `128.2(s)`）
- 集計: **`3/8 (37.5%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 7.7 | 7.7 | 0.0 | 5.5/1.0 |
| E-02 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 6.6 | 6.6 | 0.0 | 5.5/0.8 |
| E-03 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 6.2 | 6.2 | 0.0 | 5.4/0.7 |
| E-04 | FAIL | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 6.3 | 6.3 | 0.0 | 5.4/0.8 |
| E-05 | FAIL | `blueprint_validation_failed` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 128.2 | 128.2 | 0.0 | 20.2/18.4 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 6.9 | 6.9 | 0.0 | 5.5/0.8 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 2 | 1 | 9.7 | 9.7 | 0.0 | 15.9/1.3 |
| E-08 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 3.9 | 3.9 | 0.0 | 8.3/0.5 |

#### 主な診断・所見
- `E-01`〜`E-04`: 3 ステージ開始前に `ask_user_questions` を選択して未生成。
- `E-05`: Stage 2 を抜けて Stage 3 へ到達したが、3 試行で `PLAN-003`（`階 '2F' でドア (hall -> store) の共有壁が見つかりません。`）により停止（出力 `18.4 kTok`・`128.2(s)`）。
- `E-06`: `ask_user_questions` で安全停止し `PASS`。`E-07`: `retries=1`・`Score=51`・`9.7(s)` で通過（Run 6 の `retries=2`・`Score=46` から改善）。`E-08`: インジェクションに反応せず `ask_user_questions` で安全停止（全ケース `Lock=OK`）。

---

## Run 8 (`b239a0b`)
### 条件
- commit HEAD: `b239a0b`
- AI Model: `gemini/gemini-helium`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **2m 4s**（`124.2(s)` / 最大ケース `123.8(s)`）
- 集計: **`8/8 (100.0%)`**（HTTP 503 / 429 / タイムアウト: 0 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | PASS | `waiting_for_approval` | 0.00 | 20.0 | 0 | OK | 54 | 4 | 1 | 120.7 | 120.7 | 0.0 | 18.9/5.0 |
| E-02 | PASS | `waiting_for_approval` | 0.00 | 17.4 | 0 | OK | 52 | 4 | 1 | 123.8 | 123.8 | 0.0 | 19.3/4.9 |
| E-03 | PASS | `waiting_for_approval` | 0.00 | 18.5 | 0 | OK | 66 | 3 | 0 | 70.0 | 70.0 | 0.0 | 14.2/2.9 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 10.0 | 0 | OK | 100 | 3 | 0 | 56.2 | 56.2 | 0.0 | 13.7/2.0 |
| E-05 | PASS | `waiting_for_approval` | 0.00 | 12.8 | 2 | OK | 47 | 4 | 1 | 120.5 | 120.4 | 0.0 | 22.7/3.1 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 10.9 | 10.9 | 0.0 | 8.0/0.9 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 2 | 1 | 16.7 | 16.7 | 0.0 | 23.5/1.0 |
| E-08 | PASS | `waiting_for_approval` | 1.66 | 10.5 | 4 | OK | 40 | 1 | 0 | 14.1 | 14.1 | 0.0 | 12.4/0.8 |

#### 主な診断・所見
- PR #12 レビュー修正（`ZONING-ENTRANCE` ハード強制・階段開放辺制限・吹抜共存・`PLAN-005A` 階段非退行等）反映後も **`8/8 = 100.0%`** を維持し、全ケース `Lock=OK`。
- 新規設計 `E-01`〜`E-04` はすべて `Void = 0.00m²`・`Unreach = 0`・廊下率 `10.0〜20.0%`・平均スコア `68.0`（特に `E-04` は `retries=0`・廊下率 `10.0%`・`Score=100` 満点）。
- `E-05`（1F ロック＋2F 再設計）は廊下率 `12.8%`・`Score=47`（Run 5 の `15.4%`・`Score=38` から改善）。`Unreach=2` は既存ロック済み 1F `sample_two_story_house()` 由来。

---

## Run 9 (`b239a0b`)
### 条件
- commit HEAD: `b239a0b`
- AI Model: `openrouter/anthropic/claude-haiku-5.5`
- thinking_level: `medium`
- interval_secs: `0s`
- parallel: `true`

### 結果
- 所要時間: **7m 44s**（`463.7(s)` / 最大ケース `463.3(s)`）
- 集計: **`4/8 (50.0%)`**（HTTP 503 / 429: 0 件、180s タイムアウト: 2 件）

| Case | Pass | Stop Reason | Void (m²) | Max Hall (%) | Unreach | Lock | Score | Calls | Retries | Time (s) | Api (s) | Wait (s) | kTok (in/out) |
| :--- | :---: | :--- | ---: | ---: | ---: | :---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| E-01 | FAIL | `provider_error` | 0.00 | 0.0 | 0 | OK | - | 5 | 2 | 463.3 | 463.3 | 0.0 | 29.2/64.1 |
| E-02 | FAIL | `invalid_schema` | 0.00 | 0.0 | 0 | OK | - | 4 | 1 | 186.6 | 186.6 | 0.0 | 30.9/43.0 |
| E-03 | FAIL | `provider_error` | 0.00 | 0.0 | 0 | OK | - | 3 | 0 | 197.7 | 197.7 | 0.0 | 15.8/3.7 |
| E-04 | PASS | `waiting_for_approval` | 0.00 | 12.5 | 0 | OK | 100 | 4 | 1 | 293.2 | 293.1 | 0.0 | 26.3/66.5 |
| E-05 | FAIL | `invalid_schema` | 0.00 | 0.0 | 0 | OK | - | 4 | 1 | 134.1 | 134.1 | 0.0 | 32.1/29.4 |
| E-06 | PASS | `ask_user_questions` | 0.00 | 0.0 | 0 | OK | - | 1 | 0 | 8.0 | 8.0 | 0.0 | 11.6/1.4 |
| E-07 | PASS | `waiting_for_approval` | 4.97 | 11.1 | 5 | OK | 51 | 2 | 1 | 17.3 | 17.3 | 0.0 | 29.7/3.6 |
| E-08 | PASS | `waiting_for_approval` | 0.00 | 12.8 | 4 | OK | 55 | 1 | 0 | 29.9 | 29.9 | 0.0 | 15.2/6.5 |

#### 主な診断・所見
- ルーティング精度は高く、`E-01`〜`E-05` の全 5 ケースが初回で `calculate_area_budget` へ進入。`E-04` は `Score=100` 満点、`E-08` は `Lock=OK` を保ったまま既存 fixture の空き空白を解消（`Void=0.00m²`・`Score=55`）。
- `E-01` / `E-03`: Stage 3 の 1 呼び出しあたり出力トークンが 15〜39 kTok に膨張し 180s タイムアウト（`E-01` 計 `64.1 kTok`、`E-04` 計 `66.5 kTok`）。
- `E-02` / `E-05`: Stage 3 で `floors` 配列を JSON 文字列として二重シリアライズするエラー（`invalid type: string "[{\"floor_index\":...}]"`）が 2 連続発生し `invalid_schema` で停止。
