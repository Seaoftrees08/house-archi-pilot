use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ColumnId, FloorId, LockSet, MaterialRefId, Mm, ModuleGrid, OpeningId, PluginId, Point2,
    ProjectId, RoomId, Site, StairId, WallId,
};

/// 現行プロジェクトスキーマバージョン。
pub const SCHEMA_VERSION: u32 = 3;

/// `AiActivityItem.summary` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_AI_ACTIVITY_SUMMARY_CHARS: usize = 200;
/// `AiActivityItem.badge` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_AI_ACTIVITY_BADGE_CHARS: usize = 48;
/// `AiActivityItem.detail` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_AI_ACTIVITY_DETAIL_CHARS: usize = 2_000;
/// 1 メッセージあたり永続化可能な `AiActivityItem` の最大件数。
pub const MAX_AI_ACTIVITIES_PER_MESSAGE: usize = 32;
/// 1 メッセージあたり永続化可能な `WebCitation` の最大件数。
pub const MAX_WEB_CITATIONS_PER_MESSAGE: usize = 16;
/// `WebCitation.title` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_WEB_CITATION_TITLE_CHARS: usize = 200;
/// `WebCitation.url` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_WEB_CITATION_URL_CHARS: usize = 1_000;
/// `WebCitation.snippet` の最大文字数（UTF-8 文字境界基準）。
pub const MAX_WEB_CITATION_SNIPPET_CHARS: usize = 300;

/// AI 実行アクティビティの種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AiActivityKind {
    Thinking,
    ToolCall,
    Validation,
    Retry,
    Compile,
    Review,
}

/// AI 実行アクティビティの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AiActivityStatus {
    Running,
    Completed,
    Failed,
}

/// VS Code / Antigravity 風の折りたたみ可能な AI 実行アクティビティ項目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiActivityItem {
    pub id: String,
    pub kind: AiActivityKind,
    pub status: AiActivityStatus,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}

fn truncate_chars_with_ellipsis(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = s.chars().take(keep).collect();
    format!("{prefix}...")
}

/// 単一 `AiActivityItem` の文字数上限を UTF-8 文字境界を壊さず適用する。
pub fn clamp_ai_activity_item(item: &mut AiActivityItem) {
    item.summary = truncate_chars_with_ellipsis(&item.summary, MAX_AI_ACTIVITY_SUMMARY_CHARS);
    if let Some(badge) = item.badge.as_deref() {
        item.badge = Some(truncate_chars_with_ellipsis(
            badge,
            MAX_AI_ACTIVITY_BADGE_CHARS,
        ));
    }
    if let Some(detail) = item.detail.as_deref() {
        item.detail = Some(truncate_chars_with_ellipsis(
            detail,
            MAX_AI_ACTIVITY_DETAIL_CHARS,
        ));
    }
}

/// `AiActivityItem` 一覧の各要素サイズ上限と最大件数（先頭4＋省略マーカー1＋末尾27）を強制する。
pub fn clamp_ai_activities(items: &mut Vec<AiActivityItem>) {
    for item in items.iter_mut() {
        clamp_ai_activity_item(item);
    }
    if items.len() > MAX_AI_ACTIVITIES_PER_MESSAGE {
        let head_keep = 4usize;
        let tail_keep = 27usize;
        let total = items.len();
        let omitted = total - (head_keep + tail_keep);
        let mut head = items.drain(..head_keep).collect::<Vec<_>>();
        let tail_start = items.len() - tail_keep;
        let tail = items.drain(tail_start..).collect::<Vec<_>>();
        items.clear();
        items.append(&mut head);
        items.push(AiActivityItem {
            id: "omitted".to_string(),
            kind: AiActivityKind::ToolCall,
            status: AiActivityStatus::Completed,
            summary: format!("... {omitted}件を省略"),
            detail: None,
            duration_ms: None,
            badge: None,
        });
        items.extend(tail);
    }
}

/// Web 検索・URL 取得で参照した出典メタデータ（HTTPS URL のみ保持）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebCitation {
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

fn extract_host_without_port(host_part: &str) -> &str {
    if host_part.starts_with('[') {
        if let Some(end) = host_part.find(']') {
            return &host_part[1..end];
        }
        return host_part;
    }
    host_part
        .rsplit_once(':')
        .map_or(host_part, |(host, _port)| host)
}

fn is_blocked_citation_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let oct = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || oct[0] == 0
                || v4.is_multicast()
                || v4.is_broadcast()
                || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 64)
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_citation_ip(std::net::IpAddr::V4(mapped));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

fn is_valid_https_citation_url(raw: &str) -> bool {
    if raw.chars().count() > MAX_WEB_CITATION_URL_CHARS
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let host_part = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host_part.is_empty() || host_part.contains('@') {
        return false;
    }
    let host = extract_host_without_port(host_part)
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
    {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>()
        && is_blocked_citation_ip(ip)
    {
        return false;
    }
    true
}

fn citation_dedup_key(raw: &str) -> String {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return raw.to_string();
    };
    let split_idx = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host_part, suffix) = rest.split_at(split_idx);
    format!(
        "{}://{}{}",
        scheme.to_ascii_lowercase(),
        host_part.to_ascii_lowercase(),
        suffix
    )
}

/// `WebCitation` 一覧の HTTPS 制限・重複排除・文字数上限・最大件数を適用する。
pub fn clamp_web_citations(citations: &mut Vec<WebCitation>) {
    let mut seen = std::collections::HashSet::new();
    let mut cleaned = Vec::with_capacity(citations.len().min(MAX_WEB_CITATIONS_PER_MESSAGE));
    for mut item in citations.drain(..) {
        let trimmed_url = item.url.trim().to_string();
        if !is_valid_https_citation_url(&trimmed_url) {
            continue;
        }
        let dedup_key = citation_dedup_key(&trimmed_url);
        if !seen.insert(dedup_key) {
            continue;
        }
        let trimmed_title = item.title.trim();
        let title_src = if trimmed_title.is_empty() {
            trimmed_url.as_str()
        } else {
            trimmed_title
        };
        item.title = truncate_chars_with_ellipsis(title_src, MAX_WEB_CITATION_TITLE_CHARS);
        item.url = truncate_chars_with_ellipsis(&trimmed_url, MAX_WEB_CITATION_URL_CHARS);
        item.snippet = item
            .snippet
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars_with_ellipsis(s, MAX_WEB_CITATION_SNIPPET_CHARS));
        cleaned.push(item);
        if cleaned.len() >= MAX_WEB_CITATIONS_PER_MESSAGE {
            break;
        }
    }
    *citations = cleaned;
}

/// 質問カードの選択肢。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// AI ヒアリング時のワンクリック質問カード。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionCard {
    pub id: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

/// `.hap-savefile` に永続化される AI チャット履歴レコード（秘密情報は一切保持しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiChatMessageRecord {
    pub id: String,
    /// `"user"` または `"assistant"`
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionCard>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<AiActivityItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<WebCitation>,
    pub timestamp: String,
}

/// LLM 推論の思考深度プリセット（全プロバイダ共通）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ThinkingEffort {
    Low,
    #[default]
    Medium,
    High,
    ExtraHigh,
}

/// `.hap-savefile` に永続化される AI チャットセッションレコード（秘密情報は保持しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSessionRecord {
    pub session_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub thinking_effort: ThinkingEffort,
    #[serde(default)]
    pub messages: Vec<AiChatMessageRecord>,
}

/// 設計思想 7 軸（`DesignBrief` 優先順位ランキング用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DesignPrincipleAxis {
    /// 1. 暮らしの役割・音でエリア分け
    ZoningAcoustics,
    /// 2. 生活動線・家事動線
    DailyCirculation,
    /// 3. 土地・太陽・風・周囲の視線（日射取得/遮蔽含む）
    PassiveSite,
    /// 4. 頑丈さ・費用・無駄のなさ（直下率・箱形・廊下最小）
    StructureCost,
    /// 5. 広さの感じ方・居心地（視線の抜け・天井高）
    SpatialComfort,
    /// 6. 適所収納先行
    StorageFirst,
    /// 7. 数十年先の変化・将来 1F 完結
    FutureFlexibility,
}

/// 設計思想 7 軸の全一覧。
pub const ALL_DESIGN_PRINCIPLE_AXES: [DesignPrincipleAxis; 7] = [
    DesignPrincipleAxis::ZoningAcoustics,
    DesignPrincipleAxis::DailyCirculation,
    DesignPrincipleAxis::PassiveSite,
    DesignPrincipleAxis::StructureCost,
    DesignPrincipleAxis::SpatialComfort,
    DesignPrincipleAxis::StorageFirst,
    DesignPrincipleAxis::FutureFlexibility,
];

/// `DesignBrief.must_haves` の最大件数。
pub const MAX_DESIGN_BRIEF_MUST_HAVES: usize = 20;
/// `DesignBrief.avoid_list` の最大件数。
pub const MAX_DESIGN_BRIEF_AVOIDS: usize = 12;
/// 後方互換エイリアス（旧共用定数）。
pub const MAX_DESIGN_BRIEF_ITEMS: usize = MAX_DESIGN_BRIEF_AVOIDS;
/// `DesignBrief.must_haves` / `avoid_list` 各要素の最大文字数。
pub const MAX_DESIGN_BRIEF_ITEM_CHARS: usize = 80;
/// `DesignBrief.tradeoff_summary` の最大文字数。
pub const MAX_DESIGN_BRIEF_TRADEOFF_CHARS: usize = 240;

/// プロジェクトの設計方針（7 軸優先順位・必須/回避タグ・トレードオフ要約）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignBrief {
    /// 7 軸の重複なし全順序（先頭が最優先＝1 位、末尾が 7 位）。
    pub priority_ranking: Vec<DesignPrincipleAxis>,
    /// 必須要望の簡潔なタグ・短文（最大 20 件・各 80 文字以内）。
    #[serde(default)]
    pub must_haves: Vec<String>,
    /// 避けたい事項の簡潔なタグ・短文（最大 12 件・各 80 文字以内）。
    #[serde(default)]
    pub avoid_list: Vec<String>,
    /// 競合時の判断基準要約（最大 240 文字）。
    #[serde(default)]
    pub tradeoff_summary: String,
}

/// 生活動線定番 6 テンプレート識別子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationTemplateId {
    /// 帰宅ただいま手洗い（玄関 -> 洗面所）
    ReturnHandwash,
    /// トイレ手洗い（トイレ -> 洗面所）
    ToiletToWashroom,
    /// 買物搬入（玄関 または 接道側勝手口/掃き出し窓 -> パントリー/キッチン）
    GroceryToPantry,
    /// 洗濯完結（洗面脱衣/ランドリー -> バルコニー/室内干し/ファミクロ）
    LaundryFlow,
    /// 来客分離（玄関 -> LDK・トイレがプライベート寝室・脱衣室を経由しない）
    GuestSeparation,
    /// 老後 1F 完結（1F 主寝室 -> トイレ・浴室・LDK が 1F 内で近接完結）
    OneFloorAging,
}

/// 生活動線目標の優先度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationGoalPriority {
    Must,
    #[default]
    Prefer,
}

/// AI が生活スタイルから提案・承認された生活動線シナリオ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifestyleCirculationGoal {
    pub id: String,
    pub template_id: CirculationTemplateId,
    pub name: String,
    /// テンプレート既定値を基準とする許容経由部屋数上限。
    pub max_intermediate_rooms: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_distance_mm: Option<i64>,
    #[serde(default)]
    pub priority: CirculationGoalPriority,
    pub rationale: String,
}

/// プロジェクトの動線方針・生活動線目標セット。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationPreferences {
    /// ユーザーから明確な「浴室と洗面の分離」指示がある場合に true（CIRC-002 を許容）。
    #[serde(default)]
    pub allow_separate_bath_and_washroom: bool,
    /// トイレの LDK 直結・寝室経由を Error 扱いとする厳格モード（CIRC-004）。
    #[serde(default)]
    pub strict_toilet_isolation: bool,
    /// AI が生活スタイルから提案し、承認された生活動線シナリオ群。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifestyle_goals: Vec<LifestyleCirculationGoal>,
}

impl CirculationPreferences {
    pub fn is_default(&self) -> bool {
        !self.allow_separate_bath_and_washroom
            && !self.strict_toilet_isolation
            && self.lifestyle_goals.is_empty()
    }
}

/// 承認済み Blueprint のスナップショット（チャット反復ブラッシュアップ用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredBlueprintSnapshot {
    pub applied_revision: u64,
    pub blueprint_json: serde_json::Value,
}

/// プロジェクト全体の単一データモデル（Core 正本）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocument {
    pub schema_version: u32,
    pub revision: u64,
    pub id: ProjectId,
    pub metadata: ProjectMetadata,
    pub site: Site,
    pub building: Building,
    pub locks: LockSet,
    /// プラグインごとの拡張領域（プラグイン ID 名前空間ごとに分離）。
    pub plugin_extensions: BTreeMap<PluginId, serde_json::Value>,
    /// AI チャット会話履歴（旧フォーマット互換・`.hap-savefile` 永続化対象、API キー等の秘密情報は保持しない）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_chat_history: Vec<AiChatMessageRecord>,
    /// マルチセッション AI チャット履歴（`.hap-savefile` 永続化対象、API キー等の秘密情報は保持しない）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_sessions: Vec<AiSessionRecord>,
    /// 設計方針（7 軸優先順位・必須/回避タグ・トレードオフ要約）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_brief: Option<DesignBrief>,
    /// 動線方針・生活動線目標セット（Slice B-2）。
    #[serde(default, skip_serializing_if = "CirculationPreferences::is_default")]
    pub circulation_preferences: CirculationPreferences,
    /// 直近適用済み Blueprint スナップショット（Slice B-2）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_compiled_blueprint: Option<StoredBlueprintSnapshot>,
    /// 承認済み家づくり条件（Phase 1.6、旧データでは `None`＝`requirements_version = 0`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intake: Option<crate::ProjectIntake>,
}

/// プロジェクトメタデータ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMetadata {
    pub name: String,
    pub created_at_utc: String,
    pub updated_at_utc: String,
    pub estimate_profile: EstimateProfile,
}

/// 簡易概算プロファイル。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateProfile {
    pub grade: EstimateGrade,
    pub unit_price_override_jpy_per_tsubo: Option<u64>,
    pub void_area_factor: f64,
}

impl Default for EstimateProfile {
    fn default() -> Self {
        Self {
            grade: EstimateGrade::Standard,
            unit_price_override_jpy_per_tsubo: None,
            void_area_factor: 0.5,
        }
    }
}

/// 概算グレード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EstimateGrade {
    LowCost,
    Standard,
    HighGrade,
}

/// 建物全体モデル。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    pub building_footprint_offset: Point2,
    pub construction_method: ConstructionMethod,
    pub module_grid: ModuleGrid,
    pub floors: Vec<Floor>,
    pub roof: Roof,
}

/// 工法種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstructionMethod {
    WoodPostAndBeam,
    WoodTwoByFour,
    LightSteel,
    Rc,
}

/// 階。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub id: FloorId,
    pub floor_index: i32,
    pub name: String,
    pub fl_elevation: Mm,
    pub floor_height: Mm,
    pub default_ceiling_height: Mm,
    pub rooms: Vec<Room>,
    pub walls: Vec<Wall>,
    pub columns: Vec<Column>,
    pub openings: Vec<Opening>,
    pub stairs: Vec<Stair>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<Fixture>,
}

/// 部屋。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub id: RoomId,
    pub name: String,
    pub kind: RoomKind,
    /// 壁芯基準の部屋境界ポリゴン。
    pub polygon: Vec<Point2>,
    pub ceiling_height_override: Option<Mm>,
    pub is_void: bool,
    pub finish_ref_id: Option<MaterialRefId>,
    /// 施主メモ（AI プロンプト投入時はデータ扱いとし命令解釈しない）。
    pub notes: String,
}

/// 部屋種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RoomKind {
    Living,
    Kitchen,
    Bedroom,
    Bathroom,
    Toilet,
    Washroom,
    Entrance,
    Hallway,
    Storage,
    Balcony,
    Void,
    Other,
}

/// 壁。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub id: WallId,
    pub start: Point2,
    pub end: Point2,
    pub thickness: Mm,
    pub height: Mm,
    pub role: WallRole,
    pub is_load_bearing: bool,
    pub material_ref_id: Option<MaterialRefId>,
}

/// 壁役割。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WallRole {
    Exterior,
    InteriorPartition,
}

/// 柱。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub id: ColumnId,
    pub position: Point2,
    pub width: Mm,
    pub depth: Mm,
    pub kind: ColumnKind,
}

/// 柱種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ColumnKind {
    Through,
    Post,
}

/// 建具（ドア・窓）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub id: OpeningId,
    pub wall_id: WallId,
    pub kind: OpeningKind,
    /// 壁始点から開口始端までの壁方向距離（>= 0）。
    pub offset_from_start: Mm,
    pub width: Mm,
    pub height: Mm,
    pub sill_height: Mm,
    pub swing_side: SwingSide,
    pub swing_direction: SwingDirection,
}

/// 建具種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OpeningKind {
    HingedDoor,
    SlidingDoor,
    DoubleDoor,
    Window,
    FixedWindow,
}

/// 建具の勝手（壁始点→終点方向から見た左右）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SwingSide {
    Left,
    Right,
}

/// 建具の開閉方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SwingDirection {
    Pull,
    Push,
    SlidePositive,
    SlideNegative,
    None,
}

/// 建物ローカル座標系の 4 方位（+X: East, +Y: North, -X: West, -Y: South）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CardinalSide {
    North,
    South,
    East,
    West,
}

impl CardinalSide {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::North => "north",
            Self::South => "south",
            Self::East => "east",
            Self::West => "west",
        }
    }

    pub fn unit_vector(self) -> (f64, f64) {
        match self {
            Self::North => (0.0, 1.0),
            Self::South => (0.0, -1.0),
            Self::East => (1.0, 0.0),
            Self::West => (-1.0, 0.0),
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            Self::East => Self::West,
            Self::West => Self::East,
        }
    }

    pub fn is_perpendicular(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::North | Self::South, Self::East | Self::West)
                | (Self::East | Self::West, Self::North | Self::South)
        )
    }

    pub fn rotate_cw(self) -> Self {
        match self {
            Self::North => Self::East,
            Self::East => Self::South,
            Self::South => Self::West,
            Self::West => Self::North,
        }
    }

    pub fn rotate_ccw(self) -> Self {
        match self {
            Self::North => Self::West,
            Self::West => Self::South,
            Self::South => Self::East,
            Self::East => Self::North,
        }
    }
}

/// 開口部の建築的意味役割（`hap-geometry` の決定論分類正本）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OpeningSemanticRole {
    EntranceDoor,
    ServiceDoor,
    InteriorDoor,
    FixedWindow,
    SweepWindow,
    HighSideWindow,
    WaistWindow,
}

/// L字・U字階段の昇降時回り方向（平面図を上から見た進行方向の曲がり方）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairTurnDirection {
    /// 上りながら右折（時計回り）。
    #[default]
    Clockwise,
    /// 上りながら左折（反時計回り）。
    CounterClockwise,
}

/// 階段のコーナー・踊り場構成（日本の木造住宅 910mm/1000mm モジュール実務標準 5 プリセット）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairCornerStyle {
    /// フラット踊り場（L字: 1×1P 平場、U字: 2×1P 1枚踊り場、Straight: 踊り場なし）。最も安全。
    #[default]
    FlatLanding,
    /// 2 分割踊り場（U字 180°折り返しを中央 1 段差の 2 枚平場で構成。三角段なしで 1 段確保）。
    SplitLanding2,
    /// 90°あたり 2 段回り（45°分割：L字＝2段回り、U字＝4段回り）。1坪（2P×2P）U字の標準バランス型。
    Winder2Per90,
    /// 90°あたり 3 段回り（30°分割：L字＝3段回り、U字＝6段回り）。狭小・3階建・高階高向け。
    Winder3Per90,
    /// 直階段の中踊り場（Straight の途中に 1P 分のフラット踊り場を設置し転落リスクを軽減）。
    MidLanding,
}

/// 階段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stair {
    pub id: StairId,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub width: Mm,
    /// 蹴上げ段数（riser count）。
    /// 日本の木造住宅実務標準（上階床を最上踏面とする上がり切り方式）に準拠し、
    /// 例: step_count = 14 のとき蹴上 14 段・踏面 13 面（riser_height * step_count ≈ floor_height）。
    pub step_count: u16,
    pub riser_height: Mm,
    pub tread_depth: Mm,
    pub from_floor: FloorId,
    pub to_floor: FloorId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_side: Option<CardinalSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_side: Option<CardinalSide>,
    #[serde(default)]
    pub turn_direction: StairTurnDirection,
    #[serde(default)]
    pub corner_style: StairCornerStyle,
}

/// 階段種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairKind {
    Straight,
    LShaped,
    UShaped,
}

/// 屋根基礎データ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    pub kind: RoofKind,
    /// 寸勾配（例: 35 = 3.5 寸勾配、Flat は 0）。
    pub pitch_ratio_tenths: u32,
    pub eaves_overhang: Mm,
    pub ridge_elevation: Mm,
    pub material_ref_id: Option<MaterialRefId>,
}

/// 屋根形状。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RoofKind {
    Gable,
    Hip,
    Shed,
    Flat,
}

/// キッチンレイアウト種別（5形状）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum KitchenLayout {
    #[default]
    IStyle,
    LStyle,
    Peninsula,
    Island,
    ParallelTwoRow,
}

/// トイレ様式（タンクあり / タンクレス）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ToiletStyle {
    /// タンクあり（標準：奥行 760mm、背面タンク形状）
    #[default]
    Tanked,
    /// タンクレス（一体型：奥行 670mm）
    Tankless,
}

/// 洗面化粧台スタイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VanityStyle {
    #[default]
    SingleBowl,
    WideCounter,
    DoubleBowl,
}

/// 主要住宅設備の仕様（種別別タグ付き）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureSpec {
    Kitchen {
        layout: KitchenLayout,
        /// L型時の副カウンター長（主カウンター端から正面側へ伸びる長さ、mm）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secondary_length_mm: Option<Mm>,
        /// L型時の左右勝手（`facing` 正面から見て Left 側へ折れるか Right 側へ折れるか）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        l_turn_side: Option<SwingSide>,
        /// II型（ParallelTwoRow）の列間通路幅、または has_cupboard 時の背面カップボード離隔（mm、未指定時既定 950mm）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aisle_width_mm: Option<Mm>,
        /// 背面カップボード有無（奥行 450mm 固定基準、背面側へ aisle_width_mm 離して配置）。
        #[serde(default)]
        has_cupboard: bool,
    },
    Toilet {
        style: ToiletStyle,
        #[serde(default)]
        has_handwash_counter: bool,
    },
    Vanity {
        style: VanityStyle,
    },
    WashingMachine {
        #[serde(default)]
        is_drum_type: bool,
    },
    Bathtub {
        unit_size_code: String,
    },
}

/// 主要住宅設備（2D ポリゴン・3D メッシュを一意復元可能な永続モデル）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub id: crate::FixtureId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<RoomId>,
    pub name: String,
    pub spec: FixtureSpec,
    /// 設備ローカル原点（mm）：`facing`（正面＝使用者側）方向を +V、その右手を +U としたときの
    /// **背面左端コーナー `(u=0, v=0)`** の建物ローカル座標。
    pub origin: Point2,
    pub facing: CardinalSide,
    /// ローカル +U 方向（間口幅 W）、+V 方向（奥行 D）、高さ H、床面からの設置高さ elevation。
    pub width: Mm,
    pub depth: Mm,
    pub height: Mm,
    #[serde(default)]
    pub elevation: Mm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
}

/// 家具スケール視覚ガイド種別（診断・スコア非連動の人間確認用ガイド）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FurnitureGuideKind {
    DiningSet,
    Sofa,
    LowTable,
    DoubleBed,
    SingleBed,
    StudyDesk,
}
