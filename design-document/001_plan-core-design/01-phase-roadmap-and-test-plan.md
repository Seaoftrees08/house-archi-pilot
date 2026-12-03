# 01. Phase ロードマップとテスト戦略

本書は Core（Milestone 1）を下位クレートから **小刻みな Phase ごとにテストを書きながら組み上げる** ための実装順序・完了条件・決定論的ゲート基準を定義する。
全体構成は [Core 基本設計書](../core-architecture.md) を参照すること。

---

## 1. 段階的組み上げ・テスト駆動方針

### 1.1 実装サイクル（1 Phase = 1 独立検証単位）
各 Phase は `app/core-phase<N>` ブランチ（`.worktree/app-core-phase<N>`）で実装し、**その Phase の単体・境界値・異常系テストがすべて通るまで次 Phase へ進まない**。

1. **Red（失敗テスト先書き）**: 詳細設計書（02〜05）のテスト仕様に基づき、実装前に失敗するテストを書く（`docs/agent-harness.md` Layer 2 準拠）。
2. **Green（最小実装）**: 対象クレートの最小実装を行い、新規・既存テストをすべて通す。
3. **Gate（決定論的チェック）**: フォーマット・Lint・全テスト・クレート依存方向チェックを通過してから commit / PR する。
4. **No Mock-Only Illusion**: 幾何・整合性・ロック保護・ZIP永続化は実データ（決定論的フィクスチャ）で検証し、外部 LLM 通信（Phase 7）のみ決定的モック `MockLlmProvider` を併用する。

### 1.2 共通 CI ゲートパイプライン
全 Phase で以下の順（安価なチェック優先）に全項目を通過させる。

```text
1. cargo fmt --all -- --check
2. cargo clippy --workspace --all-targets -- -D warnings
3. cargo test --workspace
4. クレート依存方向チェック（Cargo.toml の禁止逆依存がないこと）
5. UTF-8（BOMなし）文字コード確認
```

---

## 2. Phase 0〜8 依存関係とブランチ対応

```mermaid
flowchart TD
    P0["Phase 0: ワークスペース骨格・共通型"]
    P1["Phase 1: 敷地・配置・法規制 & 幾何基礎"]
    P2["Phase 2: 建築データモデル & ロック"]
    P3["Phase 3: 決定論的整合性チェッカ"]
    P4["Phase 4: コマンド・差分パッチエンジン"]
    P5["Phase 5: 永続化 (.hap-savefile) & 3D連携"]
    P6["Phase 6: 簡易リアルタイム概算"]
    P7["Phase 7: アプリ内 AI 統合層 (BYOK/承認)"]
    P8["Phase 8: 薄い UI 境界 & プラグイン境界"]

    P0 --> P1
    P0 --> P2
    P1 --> P3
    P2 --> P3
    P3 --> P4
    P2 --> P5
    P4 --> P5
    P2 --> P6
    P1 --> P6
    P4 --> P7
    P5 --> P8
    P6 --> P8
    P7 --> P8
```

| Phase | 実装ブランチ名 | 対象クレート | 前提 Phase |
| :--- | :--- | :--- | :--- |
| **Phase 0** | `app/core-phase0` | ワークスペース設定、`hap-model`（共通プリミティブ） | なし |
| **Phase 1** | `app/core-phase1` | `hap-model`（敷地部）、`hap-geometry`（基礎）、`hap-validator`（`SITE-*`） | Phase 0 |
| **Phase 2** | `app/core-phase2` | `hap-model`（建物・階・部屋・壁・柱・建具・階段・屋根・ロック・拡張スロット） | Phase 0 |
| **Phase 3** | `app/core-phase3` | `hap-geometry`（干渉/包含）、`hap-validator`（`ROOM/DIM/OPEN/STRUCT/LOCK`） | Phase 1, 2 |
| **Phase 4** | `app/core-phase4` | `hap-engine` | Phase 3 |
| **Phase 5** | `app/core-phase5` | `hap-storage` | Phase 2, 4 |
| **Phase 6** | `app/core-phase6` | `hap-estimator` | Phase 1, 2 |
| **Phase 7** | `app/core-phase7` | `hap-ai` | Phase 4 |
| **Phase 8** | `app/core-phase8` | `hap-plugin-api`、`hap-app-api`、`hap-tauri` | Phase 5, 6, 7 |

---

## 3. 各 Phase の詳細設計・実装項目・必須テスト

### Phase 0: Cargo ワークスペース骨格・共通型
- **対象**: ルート `Cargo.toml`、`crates/hap-model`（基礎モジュール）
- **実装項目**:
  - Cargo ワークスペース定義（`resolver = "2"`、共通 lint 設定：`unsafe_code = "forbid"` 等）
  - 単位型 `Mm(i64)`・`Point2`・`Point3`・`ModuleGrid`（`910mm` / `1000mm` / `Custom(Mm)`）
  - 型安全 ID（`ProjectId`, `FloorId`, `RoomId`, `WallId`, `ColumnId`, `OpeningId`, `StairId`, `MaterialRefId`, `PluginId`）
  - 共通エラー型 `CoreError`（thiserror ベース、構造化コード付き）
- **必須テスト項目**:
  - **正常系**: `Mm` 四則演算・メートル/坪換算、`Point2` 生成、`ID` の JSON シリアライズ/デシリアライズ往復
  - **境界値**: `Mm(0)`、`Mm(i64::MAX)` 付近のオーバーフロー安全変換（`checked_*` / `i128` 昇格）
  - **異常系**: 不正 UUID 文字列のデシリアライズ拒否、未知フィールド付き JSON の `deny_unknown_fields` 拒否
- **完了ゲート**: `cargo test -p hap-model` / `cargo clippy --workspace --all-targets -- -D warnings`

---

### Phase 1: 敷地・配置・法規制基礎モデル & 2D 幾何基礎
- **対象**: `hap-model`（`Site`）、`hap-geometry`（基本演算）、`hap-validator`（`SITE-*` ルール）
- **実装項目**:
  - `Site`（敷地頂点ポリゴン、真北方位角 `north_azimuth_deg`、接道辺・道路幅員、建ぺい率・容積率・絶対高さ・斜線制限パラメータ）
  - `hap-geometry` 基礎：外積、線分交差判定、Shoelace 面積（`i128` 中間値）、ポリゴン閉合/自己交差判定、点の内包判定（Ray Casting / Winding）
  - `hap-validator`：`SITE-001`〜`SITE-005` 実装と `ValidationReport` 型
- **必須テスト項目**:
  - **正常系**: 矩形/L字/台形敷地の面積計算、建ぺい率/容積率/高さ制限パス
  - **境界値**: 面積ちょうど建ぺい率上限（`==` でパス、`+1mm²` でエラー）、真北 0°/359.9°、大規模座標（`100_000mm` = 100m）での `i128` オーバーフローなし確認
  - **異常系**: 頂点 2 点以下の敷地、自己交差するリボン型ポリゴン、敷地外へ 1mm はみ出す建築外周
  - **プロパティテスト（任意推奨 `proptest`）**: 任意平行移動・90°回転で多角形面積が不変であること
- **完了ゲート**: `cargo test -p hap-geometry -p hap-validator`

---

### Phase 2: 建築データモデル（Core 単一モデル）& ロック
- **対象**: `hap-model`（`ProjectDocument`, `Building`, `Floor`, `Room`, `Wall`, `Column`, `Opening`, `Stair`, `Roof`, `LockSet`, `plugin_extensions`）
- **実装項目**:
  - [02. ドメインデータモデルと座標系](./02-domain-model-and-coordinates.md) で定義する全エンティティと列挙型
  - `#[serde(deny_unknown_fields)]` の全構造体への適用
  - `LockSet`（要素ロック / 部屋ロック / 階ロック）と階層ロック解決メソッド `is_effectively_locked(...)`
  - `schema_version` 定数と空モデル・サンプル2階建て住宅フィクスチャビルダー（テストヘルパー）
- **必須テスト項目**:
  - **正常系**: 2階建て標準木造住宅モデルの構築・JSON 往復シリアライズ完全一致
  - **境界値**: 吹抜部屋（`is_void = true`）、勾配 0 の陸屋根、天井高オーバーライド有無
  - **異常系**: 未知フィールド混入 JSON の拒否、負の階高/壁厚などの型不変条件エラー、ロック階層（階ロック時に配下部屋/壁がロック判定されること）
- **完了ゲート**: `cargo test -p hap-model`

---

### Phase 3: 決定論的整合性チェッカ
- **対象**: `hap-geometry`（干渉/距離）、`hap-validator`（`ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`, `LOCK-*`）
- **実装項目**:
  - 部屋閉合・自己交差・面積・部屋同士の重複判定（`ROOM-001`〜`ROOM-003`）
  - 寸法整合（壁長・壁厚・高さ・天井高 <= 階高・開口 <= 壁高、`DIM-001`〜`DIM-003`）
  - 建具所属壁存在・壁端余白・同一壁建具重複・ドア開閉軌跡（90°扇形/引き戸移動枠）と壁/建具/階段の干渉（`OPEN-001`〜`OPEN-004`）
  - 上下階壁位置ズレ（許容差設定可能、デフォルト `0mm` または構造種別規定）、通し柱の縦方向連続性、階段の上下階接続（`STRUCT-001`〜`STRUCT-003`）
- **必須テスト項目**:
  - **正常系**: 玄関・LDK・水回り・階段・2階居室を含む完全整合プランでエラー 0 件
  - **境界値**: 壁端ぴったり（はみ出し 0mm / 1mm）、ドア軌跡が隣接壁と 1mm 離隔 vs 1mm 重複、上下階壁芯ズレ `0mm` vs 許容外
  - **異常系**: 部屋ポリゴン未閉合、壁と逆向きに浮いた窓、ドア同士の開閉干渉、階段の吹抜/上階接続欠落
- **完了ゲート**: `cargo test -p hap-geometry -p hap-validator`

---

### Phase 4: コマンド / 差分パッチエンジン
- **対象**: `hap-engine`
- **実装項目**:
  - `PatchBatch` / `PatchOp`（要素の追加・移動・変更・削除、ロック変更）および `ChangeSource`（`Human` / `AiProposal`）
  - ロック保護（`LOCK-001` / `LockedElementViolation`）：`AiProposal` はロック中要素・ロック中部屋内・ロック中階内の変更およびロック変更（ON/OFF いずれも）を機械的に拒否
  - 原子的適用（ステージング複製に全 `PatchOp` 適用 → 参照整合・`hap-validator` 検査 → 成功時のみ確定）
  - `idempotency_key` による二重適用防止、Undo / Redo スタック（`revision` 管理）
- **必須テスト項目**:
  - **正常系**: 壁移動・建具追加・部屋リネームの単一/複合バッチ適用、Undo で完全復元、Redo で再適用
  - **境界値**: 空バッチ拒否/ノーオペ扱い、同一バッチ内の相互依存変更（例：壁追加と同時にその壁へドア追加）の成功
  - **異常系**: ロックされた壁を AI パッチで変更試行 → `LockedElementViolation` かつ元モデル無傷（ロールバック）、途中の `PatchOp` が失敗した複合バッチの完全ロールバック、同一 `idempotency_key` 再送の二重適用防止（冪等応答）
- **完了ゲート**: `cargo test -p hap-engine`

---

### Phase 5: 永続化（`.hap-savefile`）& 3D ビューワー連携出力
- **対象**: `hap-storage`
- **実装項目**:
  - `.hap-savefile` ZIP パッケージャ/ローダ（`manifest.json`, `project.json`, `assets/*`）
  - `manifest.json` 内の `format_version`, `schema_version`, `project_sha256`, アセット一覧 SHA-256 検証
  - 原子的ファイル書き込み（同ディレクトリ一時ファイル → flush/sync → rename）
  - 3D ビューワー（Godot 等）別プロセス向けの `live-scene.json` スナップショット生成・原子出力
- **必須テスト項目**:
  - **正常系**: プロジェクト＋ダミーテクスチャアセットの `.hap-savefile` 保存・再読込で完全一致、拡張子検証、`live-scene.json` の出力と `revision` 更新
  - **境界値**: 日本語パス（Unicode ファイル名・部屋名）を含む保存/読込、0 バイトアセット不在状態、複数回連続上書き
  - **異常系**: 改ざんされた `project.json`（SHA-256 不一致）の検知エラー、ZIP 破損ファイル読込時の安全失敗、未知 `schema_version` の明示エラー、上書き保存途中での失敗（不正アセット参照・書込エラー等）時に既存 `.hap-savefile` が壊れないこと
- **完了ゲート**: `cargo test -p hap-storage`

---

### Phase 6: 簡易リアルタイム概算エンジン
- **対象**: `hap-estimator`
- **実装項目**:
  - 床面積集計（延床面積・吹抜除外面積・施工面積係数）および坪換算（計量法基準 `SQM_PER_TSUBO = 400.0 / 121.0` m²/坪に統一）
  - グレード設定（ローコスト / スタンダード / ハイグレード、または任意単価上書き）に応じた概算本体価格算出
  - 部屋別・階別・工法係数の内訳構造体 `EstimateSummary`
- **必須テスト項目**:
  - **正常系**: 延床 30坪 / 35坪 モデルの決定論的概算算出、グレード切替による金額変動
  - **境界値**: 床面積 0（部屋なし）のとき 0 円・ゼロ除算なし、吹抜（`is_void = true`）が延床に含まれないこと
  - **異常系**: 負の単価設定拒否、異常面積でのオーバーフロー/NaN 不発生
- **完了ゲート**: `cargo test -p hap-estimator`

---

### Phase 7: アプリ内 AI 統合層（BYOK・ツール・承認待ち状態機械）
- **対象**: `hap-ai`
- **実装項目**:
  - `LlmProvider` 非同期トレイト（BYOK 設定・秘密情報参照ハンドル型 `SecretRef` による隔離）
  - Read 系ツール 3種（`get_site_constraints`, `get_floorplan_summary`, `get_locked_elements`）と Write 提案ツール 1種（`propose_layout_patch`）
  - 実行状態機械 `AiWorkflowState`（`Idle` → `CollectingContext` → `GeneratingPatch` → `Validating` → `WAITING_FOR_APPROVAL` → `Applied` / `Rejected` / `Escalated`）
  - 有界自動修正ループ（自動修正リトライ最大 **2回**）：`hap-validator` / ロック検査エラーの生診断を LLM へ返却して再生成し、初回生成＋リトライ 2 回（計 3 回の LLM 呼び出し）で解消しない場合に打ち切り `Escalated`
  - `AiRunTrace` 記録と秘密情報（APIキー）のログ・プロンプト非漏洩サニタイズ
- **必須テスト項目（`MockLlmProvider` 使用）**:
  - **正常系**: 1回目で有効パッチ生成 → `WAITING_FOR_APPROVAL` で停止し `ProjectDocument` 未更新 → 人間承認で適用 → `Applied`
  - **有界リトライ**: 1回目で部屋未閉合エラー → 生診断返却 → 2回目で修正成功し `WAITING_FOR_APPROVAL` 到達
  - **ループ打ち切り**: 初回＋リトライ 2 回（計 3 回）の LLM 呼び出しすべてで整合性違反 → 4 回目を呼ばず `Escalated` へ遷移（API 課金防止確認）
  - **ロック保護 E2E**: ロック要素変更を提案する悪性モック出力 → `LockedElementViolation` で拒否・再提案または打ち切り、ロック要素 100% 非改変
  - **セキュリティ/異常系**: 未知フィールド含む不正 JSON 出力の拒否、タイムアウト/レート制限エラーの安全ハンドリング、トレース文字列に秘密鍵ダミー文字列が一切含まれないこと、プロンプトインジェクション文字列（部屋の備考欄に指示埋め込み）でロック要素が書き換わらないこと
- **完了ゲート**: `cargo test -p hap-ai`

---

### Phase 8: 薄い UI 境界（Tauri / 将来 GPUI）& プラグイン境界
- **対象**: `hap-plugin-api`、`hap-app-api`、`hap-tauri`
- **実装項目**:
  - `hap-plugin-api`: `Plugins/` マニフェスト解析、`ReadOnlyModelView`、`PluginExtensionPatch`（他プラグイン名前空間への書き込み禁止検証）
  - `hap-app-api`: `AppController`（単一モデル保持）、`UiCommand`（編集・Undo/Redo・保存/読込・AI実行/承認/却下・ロック切替・計算トリガー枠）、`ViewModel` スナップショット、`DomainEvent` 通知
  - `hap-tauri`: `hap-app-api` を呼び出すだけの薄い Tauri コマンドハンドラ群と最小起動確認
- **必須テスト項目**:
  - **依存方向・境界テスト**: `hap-tauri` の依存に計算・幾何・AI実装の詳細が漏れず `hap-app-api` のみを使うこと
  - **プラグイン隔離テスト**: プラグイン A が自身の名前空間にのみ追記でき、Core 本体およびプラグイン B の名前空間変更が拒否されること
  - **統合フローテスト（Headless）**: `AppController` 経由で「新規プロジェクト作成 → 敷地/部屋追加 → 整合性エラー検知 → AIパッチ承認 → 概算更新 → `.hap-savefile` 保存＆再読込 → `live-scene.json` 出力」の一連 E2E が UI フレームワークなしで完結すること
- **完了ゲート**: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全通過
