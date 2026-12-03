# 04. パッチ適用・永続化・簡易リアルタイム概算（Phase 4〜6 対象）

本書は `hap-engine`（差分パッチ・ロック保護・Undo/Redo）、`hap-storage`（`.hap-savefile` 永続化と 3D 連携スナップショット）、および `hap-estimator`（簡易リアルタイム概算）の詳細仕様を定める。

---

## 1. コマンド / 差分パッチエンジン（`hap-engine` — Phase 4）

### 1.1 `PatchBatch` と `PatchOp`
すべてのモデル変更（人間による直接編集・プロパティ欄編集・AI 提案承認後適用）を単一の構造化パッチ形式 `PatchBatch` に統一する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
    Human,
    AiProposal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchBatch {
    pub idempotency_key: String,      // 二重適用防止キー（UUID 等）
    pub source: ChangeSource,
    pub description: String,
    pub operations: Vec<PatchOp>,
}
```

**`PatchOp` 主なバリアント**:
- 敷地・建物メタ：`UpdateSite`, `UpdateBuildingMeta`, `UpdateRoof`
- 階：`AddFloor`, `UpdateFloor`, `RemoveFloor`
- 部屋・壁・柱・建具・階段：`AddRoom` / `UpdateRoom` / `RemoveRoom`、同様に `Wall` / `Column` / `Opening` / `Stair`
- ロック管理：`SetLock { target: LockTarget, locked: bool }`（`ChangeSource::Human` のみ許可）

### 1.2 原子的適用パイプラインと保護ルール
1. **空・重複チェック**: `operations` が空の場合はノーオペエラー。`idempotency_key` が履歴に存在する場合はモデルを変更せず既存の `ApplyResult`（`already_applied: true`）を返す。
2. **ロック強制検査（`LockedElementViolation`）**:
   - `source == ChangeSource::AiProposal` の場合：
     - `SetLock { .. }`（ロックの ON/OFF いずれも含む）を含む場合は即拒否。
     - 各 `PatchOp` の変更・削除対象、または追加/移動先が影響する階・部屋（共有壁含む）・部材に `LockSet` の有効ロックがかかっている場合、機械的に `LockedElementViolation { target_ids }` を返し一切適用しない。
3. **ステージング適用（ロールバック保証）**:
   - 現行 `ProjectDocument` のクローンに対し全 `PatchOp` を順次適用する。途中で存在しない ID 参照等が発生した場合は即中断し、元モデルを無傷のままエラーを返す。
4. **決定論的整合性検査（`hap-validator`）**:
   - ステージング後のモデルに対して全即時ルールを実行する。
   - `AiProposal` の場合：`Severity::Error` が 1 件でもあれば適用拒否し、`ValidationReport` を返す（`hap-ai` の自動修正ループまたは人間エスカレーションへ）。
   - `Human` の場合：構造的参照破綻（存在しない `WallId` を指す `Opening` 等）は拒否するが、設計途中の未閉合や一時的干渉は `ValidationReport` を UI 下部パネルへ返しつつ編集を許容するモード（Strict / Draft）を選択可能にする（**既定は参照整合のみ必須・幾何エラーは警告表示＋最終確定/AI承認時は必須**）。
5. **確定・履歴記録**:
   - `document.revision += 1`、Undo スタックへ逆パッチ（またはスナップショット差分）を積み、Redo スタックをクリアする。

---

## 2. 永続化と 3D 連携出力（`hap-storage` — Phase 5）

### 2.1 `.hap-savefile` コンテナ仕様
プロジェクト保存ファイルは標準 ZIP アーカイブに拡張子 **`.hap-savefile`** を付与したものとする。

```text
my_house.hap-savefile (ZIP)
├── manifest.json     # フォーマット版、スキーマ版、作成日時、SHA-256 ダイジェスト表
├── project.json      # ProjectDocument の整形済み JSON（AI・人間可読）
└── assets/           # 参考画像、敷地図、テクスチャ等（ID/相対パス参照）
    └── <asset_id>_<filename>
```

**`manifest.json` 仕様**:
- `format_version: u32`（`1`）
- `schema_version: u32`（`ProjectDocument.schema_version` と一致）
- `app_version: String`
- `project_sha256: String`（`project.json` の小文字 hex SHA-256）
- `assets: Vec<AssetEntry>`（`path`, `sha256`, `size_bytes`, `mime_type`）

### 2.2 原子的保存・安全読込・マイグレーション
- **保存（Atomic Write）**: 出力先と同じディレクトリに `.hap-savefile.tmp.<uuid>` を生成して ZIP 書き込み・`flush`/`sync_all` 完了後、`std::fs::rename` で置換する。保存失敗時に既存ファイルを破壊しない。なお、Windows 環境では別プロセスが読み取りオープンしていると共有違反（`AccessDenied`）になる場合があるため、置換時に短時間の指数バックオフリトライ（例: 最大 5 回・10〜100ms）を行う。
- **読込（Integrity Verification）**:
  1. ZIP パス走査（Zip Slip 対策：`..` や絶対パスを含むエントリを即拒否）。
  2. `manifest.json` の存在確認と `format_version` 検証。
  3. `project.json` および `assets/*` の SHA-256 検証（改ざん・破損検知）。
  4. `schema_version` に応じたマイグレーション（現行 `v1` 以降へのアップグレードフック、`v > CURRENT` は明示的な非対応エラー）。
  5. `#[serde(deny_unknown_fields)]` による `ProjectDocument` 復元。

### 2.3 別プロセス 3D ビューワー連携（`live-scene.json`）
Godot 等の 3D ビューワープロセスへデータを渡すため、指定のランタイム連携ディレクトリへ `live-scene.json` を原子的書き出し（temp 書き込み → `rename`、Windows 共有違反時は短時間指数バックオフリトライ）する。
- 含まれるデータ：`revision`, `site`（境界・真北）, `building`（各階 FL/階高/天井高、壁始終点・厚・高さ・開口座標、柱、階段、屋根形状・勾配・軒出）, `asset_dir` パス。
- 3D ビューワー側はファイル更新（mtime / `revision` 変化）をポーリングまたはファイルウォッチャで検知して自動再読み込みする。Windows での読み書き競合に備え、3D ビューワー側でも共有違反・一時的読込失敗時の短時間リトライを必須とし、将来競合が顕在化した場合は世代番号付きファイル連携（`live-scene.<rev>.json`）へ拡張できる構成とする。

---

## 3. 簡易リアルタイム概算エンジン（`hap-estimator` — Phase 6）

Milestone 1 では、詳細な積算・拾い出し（Milestone 2）の前段階として、床面積とグレードに応じた目安金額をリアルタイム表示する。

### 3.1 計算式（決定論的）
1. **各階床面積算出**:
   - `is_void == false` の部屋の 2D 面積合計を `floor_area_m2`（延床算入面積）とする。
   - `is_void == true`（吹抜等）の面積合計を `void_area_m2` とし、施工面積換算係数 `void_area_factor`（既定 `0.5`）を掛けて `construction_area_m2 = floor_area_m2 + void_area_m2 * void_area_factor` を求める。
2. **坪数換算**:
   - 計量法基準の定数 `SQM_PER_TSUBO: f64 = 400.0 / 121.0`（約 `3.3057851239669422` m²/坪）を使用し、`tsubo = construction_area_m2 / SQM_PER_TSUBO`。
3. **単価・工法係数**:
   - `EstimateGrade` 既定坪単価（仮基準テーブル、`unit_price_override_jpy_per_tsubo` があればそちらを優先）：
     - `LowCost`: 550,000 円/坪
     - `Standard`: 750,000 円/坪
     - `HighGrade`: 1,000,000 円/坪
   - `ConstructionMethod` 係数（例：`WoodPostAndBeam = 1.0`, `WoodTwoByFour = 1.02`, `LightSteel = 1.15`, `Rc = 1.35`）。
4. **算出結果 (`EstimateSummary`)**:
   - `total_floor_area_m2: f64`, `construction_area_m2: f64`, `tsubo: f64`, `estimated_price_jpy: u64`（円単位丸め）, `floor_breakdown: Vec<FloorEstimate>`

---

## 4. Phase 4〜6 テストケース一覧

| ID | 対象 Phase | テスト種別 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-E01` | Phase 4 | 正常系 | 複合パッチ（壁追加＋開口追加）適用、`revision` +1、Undo で元状態へ完全復元、Redo で再適用 |
| `T-E02` | Phase 4 | ロック保護 | ロック中部屋境界壁への `AiProposal` 移動が `LockedElementViolation` で拒否されモデル無変更 |
| `T-E03` | Phase 4 | ロック権限 | `AiProposal` の `SetLock`（`locked: true` / `false` いずれも）が即拒否されること |
| `T-E04` | Phase 4 | 原子的失敗 | 3操作中 2番目が不正 ID のとき、1番目の追加も含めて完全ロールバック |
| `T-E05` | Phase 4 | 冪等性 | 同一 `idempotency_key` の再送で二重適用されず `revision` が増えないこと |
| `T-S01` | Phase 5 | 正常系 | `.hap-savefile`（アセット2件含む）保存→再読込で `ProjectDocument`・アセット完全一致 |
| `T-S02` | Phase 5 | セキュリティ/異常 | ZIP 内 `../evil` エントリ、および SHA-256 改ざんファイルがエラー拒否されること |
| `T-S03` | Phase 5 | 原子性 | 既存 `.hap-savefile` への上書き保存途中で失敗（例: 不正アセットパス指定・書込エラー等）した際、既存ファイルのバイト列・SHA-256 が完全に保持されること |
| `T-S04` | Phase 5 | 3D連携 | `live-scene.json` が出力され、`revision` 変更が反映されること |
| `T-C01` | Phase 6 | 正常系 | 延床 $100.0\,\text{m}^2$（$10\,000\text{mm} \times 10\,000\text{mm}$、計量法基準で厳密 `30.25` 坪）・`Standard`（750,000 円/坪）・木造軸組（係数 `1.0`）で決定論的概算額 `22,687,500` 円と完全一致 |
| `T-C02` | Phase 6 | 境界値 | 部屋 0 件（面積 0）で 0 円・NaN なし、吹抜追加時は施工面積係数のみ増加 |
| `T-C03` | Phase 6 | 異常系 | 不正係数（負値 / NaN / `> 1.0`）入力でバリデーションエラー |
