# 03. 幾何計算と決定論的整合性チェック（Phase 1 / Phase 3 対象）

本書は `hap-geometry`（整数ベース幾何演算）および `hap-validator`（決定論的整合性・法規制チェックと診断モデル）の詳細仕様を定める。

---

## 1. 整数ベース 2D 幾何アルゴリズム（`hap-geometry`）

丸め誤差による「環境によって閉合判定が変わる」不具合を防ぐため、位相・交差・面積比較の中核演算は **`i128` 整数演算** で実行する。

### 1.1 基本演算仕様
1. **外積・向き判定 (`orient2d`)**:
   - 点 $A, B, C$ に対し $(B_x - A_x)(C_y - A_y) - (B_y - A_y)(C_x - A_x)$ を `i128` で計算し、符号（正・負・0）で左折・右折・共線を決定論的に判定する。
2. **倍面積（Shoelace Formula）**:
   - 頂点列 $P_0, \dots, P_{n-1}$ の符号付き 2 倍面積 $2A = \sum (x_i y_{i+1} - x_{i+1} y_i)$ を `i128` で算出する。
   - 面積比較（建ぺい率や最小面積判定）では原則として `2A` のまま比較し、表示用 `m²`（`f64`）への変換のみ最後に $|2A| / 2\,000\,000.0$ を行う。
3. **線分交差・重複判定**:
   - 外積符号＋AABB（軸平行境界ボックス）判定により「端点を除いた真の交差」「端点の接触」「同一直線上の部分重複」を厳密に区別する。
4. **ポリゴン閉合・自己交差・包含判定**:
   - 頂点数が 3 未満、連続重複頂点あり、`2A == 0`、または非隣接辺同士が交差・接触する場合は不正ポリゴンとする。
   - **点内包・ポリゴン内包**: Ray Casting（整数外積＋AABB 併用）および全辺非交差＋1点内包チェックで、敷地内包や部屋重複（共通面積 > 0）を判定する。
5. **ドア開閉軌跡干渉判定**:
   - 開き戸（`HingedDoor`）は蝶番中心・半径 $W$（建具幅）・90°扇形領域、引き戸（`SlidingDoor`）は戸袋側スライド矩形領域を生成し、他の壁（所属壁を除く）・他建具の開閉領域・階段占有領域との交差を検査する。
   - 円弧（扇形）と線分の交差も、線分端点距離平方と投影点距離平方を `i128` 比較（$\Delta^2 \le W^2$）することで `sqrt` 誤差なしに判定する。

---

## 2. 診断モデル（`ValidationReport` / `Diagnostic`）

UI の下部パネル（クリックジャンプ）と、AI 自動修正ループ（生診断フィードバック）の双方で共通利用する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,   // AIパッチ適用不可・設計破綻
    Warning, // 注意喚起（人間操作時は適用可、AIは原則回避）
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub rule_id: String,               // 例: "ROOM-001", "OPEN-004"
    pub severity: Severity,
    pub floor_id: Option<FloorId>,
    pub target_ids: Vec<String>,       // 該当要素 ID 文字列リスト
    pub location: Option<Point2>,      // UI ジャンプ先座標
    pub message: String,               // 人間・AI向けの具体的診断メッセージ
    pub expected: Option<String>,      // 期待条件（例: "<= 120.0 m2"）
    pub actual: Option<String>,        // 実測値（例: "124.5 m2"）
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub diagnostics: Vec<Diagnostic>,
}
```
- `ValidationReport::has_errors()` は `Severity::Error` が 1 件以上ある場合に `true` を返す。

---

## 3. 決定論的検査ルール一覧（`hap-validator`）

### 3.1 敷地・法規制ルール（Phase 1）
| Rule ID | 重要度 | 検査内容 | エラー / 警告条件 |
| :--- | :--- | :--- | :--- |
| `SITE-001` | `Error` | 敷地ポリゴン妥当性 | 頂点 < 3、面積 0、または自己交差あり |
| `SITE-002` | `Error` | 建物外周の敷地内包 | 1F/上階の建築領域（`building_footprint_offset` 適用後）が敷地境界をはみ出す |
| `SITE-003` | `Error` | 建ぺい率チェック | 建築面積 / 敷地面積 × 100 > `building_coverage_limit_percent` |
| `SITE-004` | `Error` | 容積率チェック | 延床面積（吹抜等除外後） / 敷地面積 × 100 > `floor_area_ratio_limit_percent` |
| `SITE-005` | `Error` | 絶対高さ・簡易斜線制限 | `Roof.ridge_elevation > max_height` または境界からの水平距離に基づく斜線制限超過 |

### 3.2 部屋閉合・重複ルール（Phase 3）
| Rule ID | 重要度 | 検査内容 | エラー / 警告条件 |
| :--- | :--- | :--- | :--- |
| `ROOM-001` | `Error` | 部屋ポリゴン閉合・自己交差 | 頂点 < 3、自己交差あり、または隣接辺が重なる不正閉合 |
| `ROOM-002` | `Error` | 最小面積チェック | 面積が 0、または実用最小面積（例: $0.25\,\text{m}^2 = 250\,000\,\text{mm}^2$）未満 |
| `ROOM-003` | `Error` | 同一階内の部屋重複 | 同一階で 2 つの部屋ポリゴンが面積 > 0 で重複している |

### 3.3 寸法整合性ルール（Phase 3）
| Rule ID | 重要度 | 検査内容 | エラー / 警告条件 |
| :--- | :--- | :--- | :--- |
| `DIM-001` | `Error` | 基本寸法の正値性 | 壁長 `== 0`、壁厚 `<= 0`、壁高 `<= 0`、階高 `<= 0`、建具幅/高 `<= 0` |
| `DIM-002` | `Error` | 天井高と階高の整合 | `default_ceiling_height > floor_height` または `ceiling_height_override > floor_height` |
| `DIM-003` | `Error` | 開口高さと壁高の整合 | `sill_height + Opening.height > Wall.height` |

### 3.4 建具配置・干渉ルール（Phase 3）
| Rule ID | 重要度 | 検査内容 | エラー / 警告条件 |
| :--- | :--- | :--- | :--- |
| `OPEN-001` | `Error` | 所属壁の存在整合 | `Opening.wall_id` が同一階 `walls` に存在しない |
| `OPEN-002` | `Error` | 壁端はみ出しチェック | `offset_from_start + width > wall_length`（または負オフセット） |
| `OPEN-003` | `Error` | 同一壁上の建具重複 | 同じ `wall_id` 上で開口区間 `[offset, offset + width]` が重なる |
| `OPEN-004` | `Error` | ドア開閉軌跡・階段干渉 | ドアの開閉扇形（または引き戸移動帯）が他壁・他ドア軌跡・階段領域と交差 |

### 3.5 上下階・構造基礎整合性ルール（Phase 3）
| Rule ID | 重要度 | 検査内容 | エラー / 警告条件 |
| :--- | :--- | :--- | :--- |
| `STRUCT-001` | `Warning` / `Error` | 上下階壁位置ズレ | 上階（2F）の耐力壁（`is_load_bearing == true`）直下に、1F の壁線分が許容誤差（規定 `0mm`、設定可能）以内で存在しない場合（耐力壁ズレは `Error`、非耐力間仕切の大幅ズレは情報/`Warning`） |
| `STRUCT-002` | `Error` | 通し柱の縦方向連続性 | `ColumnKind::Through` が上階または下階の対応座標に連続配置されていない |
| `STRUCT-003` | `Error` | 階段の上下階接続整合 | `Stair.from_floor` / `to_floor` の存在不備、または上階側の対応平面位置に吹抜/階段開口（非居室）がなく居室床と衝突 |

### 3.6 ロック保護ルール（Phase 4 連携）
| Rule ID | 重要度 | 検査内容 | エラー条件 |
| :--- | :--- | :--- | :--- |
| `LOCK-001` | `Error` | AI によるロック領域改変 | `ChangeSource::AiProposal` がロック中要素・ロック部屋境界壁・ロック階要素を変更、またはロック解除を要求 |

---

## 4. 即時検証と重い性能計算の分離

1. **即時整合性検証（Core Milestone 1）**:
   - 上記 `SITE-*`, `ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`, `LOCK-*` はすべて O(N²) 以下の高速な整数2D計算であり、パッチ適用・AI提案検証・UI編集のたびに**毎回自動実行**する（100室未満の住宅規模で数ミリ秒以内）。
2. **重い性能計算（Milestone 3 以降）**:
   - 2026年基準の構造/壁量計算・省エネ（UA値/ηAC値/一次エネ）・換気計算は自動実行せず、`hap-app-api` 上の手動実行コマンド経由でのみ起動する。

---

## 5. Phase 1 / Phase 3 テストケース一覧

| ID | 対象 Phase | ルール/機能 | テスト内容と期待結果 |
| :--- | :--- | :--- | :--- |
| `T-G01` | Phase 1 | Shoelace 面積 | 9100mm × 5460mm 矩形の面積が厳密に $49.686\,\text{m}^2$ となること |
| `T-G02` | Phase 1 | `SITE-001` | 蝶ネクタイ型（自己交差）敷地ポリゴンで `SITE-001` Error |
| `T-G03` | Phase 1 | `SITE-002/003/004` | 建ぺい率上限ちょうどでパス、`+1mm²` 相当のはみ出しで `SITE-003` Error |
| `T-G04` | Phase 1 | `SITE-005` | 最高高さ `10_000mm` 制限に対し `10_000mm` はパス、`10_001mm` で `SITE-005` Error |
| `T-V01` | Phase 3 | `ROOM-001/003` | 隣接部屋（辺共有のみ）はパス、1mm 重複させると `ROOM-003` Error |
| `T-V02` | Phase 3 | `DIM-002/003` | `sill_height(2000) + height(1000) > wall.height(2700)` で `DIM-003` Error |
| `T-V03` | Phase 3 | `OPEN-002/003` | 壁長 `1820mm` に対し `offset(1000) + width(820)` はパス、`width(821)` で `OPEN-002` Error |
| `T-V04` | Phase 3 | `OPEN-004` | 開き戸の 90° 開閉軌跡が直交壁または隣接ドア軌跡と交差すると `OPEN-004` Error |
| `T-V05` | Phase 3 | `STRUCT-001/002` | 2F 耐力壁が 1F 壁から `455mm` ズレると `STRUCT-001` Error、通し柱欠落で `STRUCT-002` Error |
