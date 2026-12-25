use hap_model::{FloorId, Point2};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub rule_id: String,
    pub severity: Severity,
    pub floor_id: Option<FloorId>,
    pub target_ids: Vec<String>,
    pub location: Option<Point2>,
    pub message: String,
    pub expected: Option<String>,
    pub actual: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationReport {
    pub diagnostics: Vec<Diagnostic>,
}

impl ValidationReport {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn has_rule(&self, rule_id: &str) -> bool {
        self.diagnostics.iter().any(|d| d.rule_id == rule_id)
    }
}

/// 施主向けの平易な説明（「なぜ問題か」）をルール ID から決定論的に返す。
pub fn plain_explanation_for_rule(rule_id: &str) -> &'static str {
    match rule_id {
        "SITE-001" => "敷地境界が正しく閉じていないため、配置や法規のチェックができません。",
        "SITE-002" => "建物が敷地からはみ出しており、建築できません。",
        "SITE-003" => {
            "建ぺい率の上限を超えています。1階面積やバルコニーの大きさを調整してください。"
        }
        "SITE-004" => "容積率の上限を超えています。延床面積を減らす必要があります。",
        "SITE-005" => "高さ制限または北側斜線制限を超えており、屋根高・階高の調整が必要です。",
        "ROOM-001" => "部屋の形が正しく閉じていないか、線が交差しています。",
        "ROOM-002" => "部屋が小さすぎて実生活で利用できない面積になっています。",
        "ROOM-003" => "同じ階で部屋同士が重なっており、施工できません。",
        "DIM-001" | "DIM-002" | "DIM-003" => "壁や建具・天井の高さ設定が階高と矛盾しています。",
        "OPEN-001" | "OPEN-002" | "OPEN-003" => {
            "ドアや窓が壁の外にはみ出しているか、他の建具と重なっています。"
        }
        "OPEN-004" => "ドアの開く軌道が壁や階段・他のドアとぶつかります。",
        "WALL-001" => "外壁が一周閉じておらず、雨風を防ぐ外皮が成立していません。",
        "WALL-002" | "WALL-003" => "壁が重複しているか、部屋の中を横切っています。",
        "STRUCT-001" => "2階の壁の下に1階の壁がないため、耐震性や構造コストが悪化します。",
        "STRUCT-002" => "通し柱が上下階で揃っておらず、構造の連続性が失われます。",
        "STRUCT-003" => "階段の上り口または降り口が壁等で塞がれており、安全に昇降できません。",
        "STAIR-001" => "2階以上があるのに階をつなぐ階段がありません。",
        "STAIR-002" => "階段の種別（直・L字・U字）と出入口の向き・コーナー形式が矛盾しています。",
        "STAIR-003" => "階段の幅・蹴上・踏面・回り段寸法が建築基準法や安全基準を満たしていません。",
        "CIRC-001" => "玄関から外へ出るドアがないため、家に出入りできません。",
        "CIRC-002" => "浴室と洗面脱衣室が離れており、入浴時の着替えや洗濯動線が不便になります。",
        "CIRC-003" => "個室や水回りに扉がないため、プライバシーや臭気・湿気を防げません。",
        "CIRC-004" => "トイレがLDK直結または寝室経由のみになっており、音や匂いが気になります。",
        "LAW-001" => {
            "バルコニーが大きすぎるか出幅が1m/2mを超えており、面積算入やコスト増になります。"
        }
        "LAW-002" => {
            "居室の窓面積が床面積の1/7目安を下回っており、採光不足の恐れがあります（係数1.0簡易目安）。"
        }
        "PLAN-001" => {
            "建物の中にどの部屋にも割り当てられていないデッドスペース（空白）があります。"
        }
        "PLAN-002" => "廊下が広すぎて、居室に使える面積を圧迫しています。",
        "PLAN-003" => "玄関から通り抜けルールを守って行けない部屋があります。",
        "PLAN-004" => "同じ名前の部屋が離れ小島（飛び地）に分かれています。",
        "PLAN-005A" | "PLAN-005B" => "水回りや居室の幅・広さが実用最小寸法を下回っています。",
        "PLAN-005C" => {
            "収納不足・騒音隣接・無窓居室・複雑な部屋形状など居住性の改善余地があります。"
        }
        "PLAN-006" => "子ども部屋など同種の複数個室で広さの差が大きく、不公平感が生じやすいです。",
        "PLAN-007" => "実測の延床坪数が目標坪数から大きく乖離しています。",
        "PLAN-008" => "2階以上のトイレや浴室が1階のLDK・寝室の真上にあり、排水音が響きやすいです。",
        "PLAN-009" => "居室の中に家具を無理なく置けるまとまった長方形スペースが不足しています。",
        _ => "設計ルール・法規制の確認項目です。",
    }
}
