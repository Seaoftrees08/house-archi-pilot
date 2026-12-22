# 公開「住宅間取りベンチマーク」化 簡易草案（次課題）

> 本書は Milestone 1.5 Phase 1.5a-1（PR #12）では実装しない、次課題向けの簡易草案です。

## 1. 目的
- 既存の汎用 LLM ベンチマークでは測れない **「2D 空間推論 × 構造・動線制約 × 厳密ツール呼び出し」** を、誰でも BYOK（自分の API キー）で決定論的に採点・比較できる「日本の注文住宅間取りベンチマーク」として整備する。
- 基準モデルの候補例：`GPT-6 Luna (medium)` / `Gemini Helium (medium)`（＋ `Gemini 4 Hydrogen` 等の比較枠）。

## 2. 評価軸（決定論的採点＋任意補助）

### 主指標（3 本柱・Rust で決定論的採点）
| 軸 | 何を測るか | 主な指標 | 既存実装 |
| :--- | :--- | :--- | :--- |
| **1. 成立性・安全性（Gate）** | 破綻なく安全に成立・停止するか | Pass Rate（%）、ロック非改変率 `100%`、不可能条件（`E-06`）の安全停止 | 実装済み（`PLAN-*` / `WALL-*` / `STRUCT-*` / `LOCK-001`） |
| **2. 建築品質（Quality）** | 合格案同士の間取りの出来 | Quality Score（0〜100 点：突起・極小収納・騒音隣接・無窓居室・芯揃え・廊下率を自動減点） | 実装済み（`score_floorplan_quality`） |
| **3. 実用効率（Speed / Cost）** | 実用アプリで待てる速度・コストか | Avg API Time（`api_ms`、待機 `wait_ms` 分離）、一発合格率（`retries=0`）、消費トークン（in/out） | 実装済み（`InstrumentedPacedProvider`） |

### 次課題で追加を検討する指標
- **要望充足率（Requirement Fidelity）** — 現状未実装
  - AI が要件を勝手に縮小して破綻を回避する抜け穴を防ぐための決定論的チェック（例：延床面積が目標 ±15% 以内、指定室数・室種の一致、LDK の主採光方位）。
- **補助指標（任意）**
  - 決定論的ルールで拾いきれない家事動線・外観・居心地の評価は、Phase 1.5b の別 AI レビュー（LLM-as-a-Judge）または 2D 図面（SVG）目視確認を補助軸として扱う。

## 3. 公開・再現性のための最小追加タスク
1. **サマリーメタ情報の追加**: `prompt_version` および `provider_error_cases`（HTTP 503/429 等の外部障害件数）を `EvalSuiteSummary` に記録し、異なる時点・モデルの結果を公平に比較できるようにする。
2. **レポート自動保存オプション**: `HAP_EVAL_OUT`（または既定の `target/evals/<timestamp>_<model>.json`）へ JSON / Markdown レポートを保存する。
3. **実行ガイドとベースライン表の整備**: `docs/` に 3 ステップの実行手順と、基準モデルの実測ベースライン表を追加し、`README.md` からリンクする。

## 4. 既存基盤（参照）
- 層 2 実 LLM ベンチマーク: [phase19_evals_live_bench.rs](../crates/hap-ai/tests/phase19_evals_live_bench.rs)
- 実行設定テンプレート: [.env.example](../.env.example)
- 品質スコアラー: [plan_quality.rs](../crates/hap-validator/src/plan_quality.rs)
- Milestone 1.5 Evals 計画正本: [01-roadmap-and-evals-plan.md](../design-document/005_plan-milestone1-5-ai-floorplan-quality/01-roadmap-and-evals-plan.md)
