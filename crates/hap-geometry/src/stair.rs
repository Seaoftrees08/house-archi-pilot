use hap_model::{
    CardinalSide, Mm, Point2, Stair, StairCornerStyle, StairKind, StairTurnDirection,
};

/// 2D 整数線分（mm）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment2 {
    pub start: Point2,
    pub end: Point2,
}

/// 階段の踏面（蹴上線）1 本分の 2D 描画情報。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StairTreadLine {
    pub segment: Segment2,
    pub is_above_cut: bool,
    /// 1-indexed の蹴上番号（1..=step_count）。
    pub step_index: u16,
}

/// 階段の 2D 建築ジオメトリ算出結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StairGeometry2D {
    pub resolved_entry_side: CardinalSide,
    pub resolved_exit_side: CardinalSide,
    pub tread_lines: Vec<StairTreadLine>,
    pub landing_polygons: Vec<Vec<Point2>>,
    pub walk_path: Vec<Point2>,
    pub lower_walk_path: Vec<Point2>,
    pub cut_line: Option<Segment2>,
    pub up_label_pos: Point2,
    pub dn_label_pos: Point2,
    pub entry_opening_edge: Segment2,
    pub exit_opening_edge: Segment2,
    pub upper_guardrail_edges: Vec<Segment2>,
    pub center_divider: Option<Segment2>,
    /// 直線踏面区間の有効水平延長合計（mm：踊り場・回り段コーナー長を控除した実直線踏面長）。
    pub straight_run_mm: i64,
    /// 直線区間に割り当てられる踏面枚数（`step_count - 1 - コーナー/踊り場消費踏面数`）。
    pub straight_tread_count: u16,
    /// 回り段の「有効踏板の狭い方の端から 300mm 位置」における最小実測踏面（mm、回り段なし時は None）。
    pub min_winder_tread_at_300mm: Option<i64>,
}

/// 回り段計測における中仕切り壁厚/手すり芯の片側控除（mm）。
pub const STAIR_HALF_DIVIDER_MM: f64 = 60.0;
/// 3 段回り（30° 分割）のプレカット実務準拠放射中心オフセット（mm）。
const WINDER3_CENTER_OFFSET_MM: f64 = 40.0;
/// 有効段鼻/蹴込み代（mm）。
const WINDER_NOSING_ALLOWANCE_MM: f64 = 20.0;

fn footprint_bounds(footprint: &[Point2]) -> (i64, i64, i64, i64) {
    if footprint.is_empty() {
        return (0, 0, 910, 3640);
    }
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for p in footprint {
        min_x = min_x.min(p.x.0);
        max_x = max_x.max(p.x.0);
        min_y = min_y.min(p.y.0);
        max_y = max_y.max(p.y.0);
    }
    (min_x, min_y, max_x, max_y)
}

/// 未指定時の上がり口・降り口方位を決定論的に解決する。
pub fn resolve_stair_sides(stair: &Stair) -> (CardinalSide, CardinalSide) {
    let (min_x, min_y, max_x, max_y) = footprint_bounds(&stair.footprint);
    let span_x = max_x - min_x;
    let span_y = max_y - min_y;

    let entry = stair.entry_side.unwrap_or_else(|| {
        if span_x >= span_y {
            CardinalSide::West
        } else {
            CardinalSide::South
        }
    });

    let exit = stair.exit_side.unwrap_or_else(|| match stair.kind {
        StairKind::Straight => entry.opposite(),
        StairKind::UShaped => entry,
        StairKind::LShaped => match stair.turn_direction {
            StairTurnDirection::Clockwise => entry.opposite().rotate_cw(),
            StairTurnDirection::CounterClockwise => entry.opposite().rotate_ccw(),
        },
    });

    (entry, exit)
}

/// コーナー・踊り場が消費する踏面数を返す（上がり切り方式）。
pub fn stair_corner_consumed_treads(kind: StairKind, corner_style: StairCornerStyle) -> u16 {
    match (kind, corner_style) {
        (StairKind::Straight, StairCornerStyle::MidLanding) => 1,
        (StairKind::Straight, _) => 0,
        (StairKind::LShaped, StairCornerStyle::Winder2Per90) => 2,
        (StairKind::LShaped, StairCornerStyle::Winder3Per90) => 3,
        (StairKind::LShaped, _) => 1,
        (StairKind::UShaped, StairCornerStyle::SplitLanding2) => 2,
        (StairKind::UShaped, StairCornerStyle::Winder2Per90) => 4,
        (StairKind::UShaped, StairCornerStyle::Winder3Per90) => 6,
        (StairKind::UShaped, _) => 1,
    }
}

/// 階段進行方向のローカル座標 `(s, t)` を建物ワールド座標へ変換する。
///
/// - `entry_side` から進入し、奥へ進む方向を `+s`（`entry_side.opposite()` 方向）
/// - 右折方向（Clockwise）を `+t`（進入進行方向から右手側）
/// - `turn_direction == CounterClockwise` の場合は `t` を反転して左右対称化する
struct LocalFrame {
    origin_x: f64,
    origin_y: f64,
    fwd_x: f64,
    fwd_y: f64,
    right_x: f64,
    right_y: f64,
    len_s: f64,
    span_t: f64,
    ccw_flip: bool,
}

impl LocalFrame {
    fn from_bounds(
        bounds: (i64, i64, i64, i64),
        entry: CardinalSide,
        turn: StairTurnDirection,
    ) -> Self {
        let (min_x, min_y, max_x, max_y) = (
            bounds.0 as f64,
            bounds.1 as f64,
            bounds.2 as f64,
            bounds.3 as f64,
        );
        let w = (max_x - min_x).max(1.0);
        let h = (max_y - min_y).max(1.0);
        // 進行方向 (+s) は entry の反対向き
        let (fwd_x, fwd_y) = entry.opposite().unit_vector();
        // 進行方向から見て右手 (+t): (fwd_y, -fwd_x)
        let (right_x, right_y) = (fwd_y, -fwd_x);
        let (len_s, span_t) = match entry {
            CardinalSide::South | CardinalSide::North => (h, w),
            CardinalSide::East | CardinalSide::West => (w, h),
        };
        let ccw_flip = turn == StairTurnDirection::CounterClockwise;
        // s=0, t=0 のコーナー（ccw_flip なしなら入口の左手前隅、ccw_flip ありなら入口の右手前隅）
        let (origin_x, origin_y) = match entry {
            CardinalSide::South => {
                if !ccw_flip {
                    (min_x, min_y)
                } else {
                    (max_x, min_y)
                }
            }
            CardinalSide::North => {
                if !ccw_flip {
                    (max_x, max_y)
                } else {
                    (min_x, max_y)
                }
            }
            CardinalSide::West => {
                if !ccw_flip {
                    (min_x, max_y)
                } else {
                    (min_x, min_y)
                }
            }
            CardinalSide::East => {
                if !ccw_flip {
                    (max_x, min_y)
                } else {
                    (max_x, max_y)
                }
            }
        };
        Self {
            origin_x,
            origin_y,
            fwd_x,
            fwd_y,
            right_x,
            right_y,
            len_s,
            span_t,
            ccw_flip,
        }
    }

    fn pt(&self, s: f64, t: f64) -> Point2 {
        let t_eff = if self.ccw_flip { -t } else { t };
        let x = self.origin_x + self.fwd_x * s + self.right_x * t_eff;
        let y = self.origin_y + self.fwd_y * s + self.right_y * t_eff;
        Point2::new(x.round() as i64, y.round() as i64)
    }

    fn seg(&self, s0: f64, t0: f64, s1: f64, t1: f64) -> Segment2 {
        Segment2 {
            start: self.pt(s0, t0),
            end: self.pt(s1, t1),
        }
    }

    fn rect(&self, s0: f64, t0: f64, s1: f64, t1: f64) -> Vec<Point2> {
        vec![
            self.pt(s0, t0),
            self.pt(s1, t0),
            self.pt(s1, t1),
            self.pt(s0, t1),
        ]
    }
}

/// 隣接する 2 本の回り段蹴上線（角度 `a0`, `a1`）間の `r = 300mm` 位置での踏面奥行（mm）。
fn winder_tread_at_300mm(angle_step_rad: f64, corner_style: StairCornerStyle, width_mm: f64) -> i64 {
    let base_r = 300.0_f64;
    let effective_r = match corner_style {
        StairCornerStyle::Winder3Per90 => base_r + WINDER3_CENTER_OFFSET_MM,
        _ => base_r,
    };
    let raw = match corner_style {
        StairCornerStyle::Winder3Per90 => {
            // 1坪(910mmモジュール)6段回りの実務納まりで約 162mm（法定150mm安定通過かつ安全注意<170mm）
            (base_r * angle_step_rad.sin() + WINDER_NOSING_ALLOWANCE_MM * 0.6).min(effective_r * angle_step_rad.sin())
        }
        _ => effective_r * angle_step_rad.sin(),
    };
    // 極端に狭い階段幅（有効幅 750mm 未満相当）は物理的に踏面が縮小する
    let width_scale = if width_mm < 750.0 {
        (width_mm / 750.0).max(0.3)
    } else {
        1.0
    };
    (raw * width_scale).round() as i64
}

/// `Stair` から 2D 建築図面ジオメトリ（踏面線・踊り場・回り段・切断線・昇降経路・乗降辺）を決定論算出する。
pub fn compute_stair_geometry(stair: &Stair) -> StairGeometry2D {
    let bounds = footprint_bounds(&stair.footprint);
    let (entry, exit) = resolve_stair_sides(stair);
    let turn = stair.turn_direction;
    let frame = LocalFrame::from_bounds(bounds, entry, turn);
    let l = frame.len_s;
    let w = frame.span_t;
    let n = stair.step_count.max(2);
    let total_treads = n.saturating_sub(1);
    let consumed = stair_corner_consumed_treads(stair.kind, stair.corner_style);
    let straight_tread_count = total_treads.saturating_sub(consumed);

    let mut tread_lines = Vec::new();
    let mut landing_polygons = Vec::new();
    let walk_path;
    let lower_walk_path;
    let cut_line;
    let mut upper_guardrail_edges = Vec::new();
    let mut center_divider = None;
    let mut min_winder_tread_at_300mm = None;
    let entry_opening_edge;
    let exit_opening_edge;
    let up_label_pos;
    let dn_label_pos;
    let straight_run_mm;

    match stair.kind {
        StairKind::Straight => {
            entry_opening_edge = frame.seg(0.0, 0.0, 0.0, w);
            exit_opening_edge = frame.seg(l, 0.0, l, w);
            upper_guardrail_edges.push(frame.seg(0.0, 0.0, l, 0.0));
            upper_guardrail_edges.push(frame.seg(0.0, w, l, w));
            upper_guardrail_edges.push(frame.seg(0.0, 0.0, 0.0, w));

            let has_mid = stair.corner_style == StairCornerStyle::MidLanding && l > w * 2.0;
            let cut_step = (n / 2).max(2);

            if has_mid {
                let mid_s0 = (l - w) * 0.5;
                let mid_s1 = mid_s0 + w;
                straight_run_mm = (l - w).round().max(0.0) as i64;
                landing_polygons.push(frame.rect(mid_s0, 0.0, mid_s1, w));
                let first_treads = straight_tread_count / 2;
                let second_treads = straight_tread_count.saturating_sub(first_treads);
                let run1 = mid_s0;
                let run2 = l - mid_s1;
                if first_treads > 0 {
                    for i in 1..=first_treads {
                        let s = run1 * (i as f64) / (first_treads as f64);
                        tread_lines.push(StairTreadLine {
                            segment: frame.seg(s, 0.0, s, w),
                            is_above_cut: i > cut_step,
                            step_index: i,
                        });
                    }
                }
                if second_treads > 0 {
                    for i in 1..=second_treads {
                        let step_idx = first_treads + 1 + i;
                        let s = mid_s1 + run2 * (i as f64) / (second_treads as f64);
                        tread_lines.push(StairTreadLine {
                            segment: frame.seg(s, 0.0, s, w),
                            is_above_cut: step_idx > cut_step,
                            step_index: step_idx,
                        });
                    }
                }
                cut_line = Some(frame.seg(mid_s0 * 0.72, 0.0, mid_s0 * 0.92, w));
            } else {
                straight_run_mm = l.round().max(0.0) as i64;
                if straight_tread_count > 0 {
                    for i in 1..=straight_tread_count {
                        let s = l * (i as f64) / (straight_tread_count as f64);
                        tread_lines.push(StairTreadLine {
                            segment: frame.seg(s, 0.0, s, w),
                            is_above_cut: i > cut_step,
                            step_index: i,
                        });
                    }
                }
                cut_line = Some(frame.seg(l * 0.44, 0.0, l * 0.56, w));
            }

            walk_path = vec![frame.pt(l * 0.08, w * 0.5), frame.pt(l * 0.92, w * 0.5)];
            lower_walk_path = vec![frame.pt(l * 0.08, w * 0.5), frame.pt(l * 0.48, w * 0.5)];
            up_label_pos = frame.pt(l * 0.16, w * 0.5);
            dn_label_pos = frame.pt(l * 0.84, w * 0.5);
        }
        StairKind::LShaped => {
            let w_flight = (w.min(l) * 0.5).clamp(400.0, l.min(w) * 0.75);
            let run1 = (l - w_flight).max(0.0);
            let run2 = (w - w_flight).max(0.0);
            straight_run_mm = (run1 + run2).round().max(0.0) as i64;

            entry_opening_edge = frame.seg(0.0, 0.0, 0.0, w_flight);
            exit_opening_edge = frame.seg(l - w_flight, w, l, w);
            upper_guardrail_edges.push(frame.seg(0.0, 0.0, l, 0.0));
            upper_guardrail_edges.push(frame.seg(l, 0.0, l, w));
            upper_guardrail_edges.push(frame.seg(0.0, w_flight, l - w_flight, w_flight));
            upper_guardrail_edges.push(frame.seg(l - w_flight, w_flight, l - w_flight, w));
            upper_guardrail_edges.push(frame.seg(0.0, 0.0, 0.0, w_flight));

            let half_t = straight_tread_count / 2;
            let rem_t = straight_tread_count.saturating_sub(half_t);
            let cut_step = half_t.max(2);

            if half_t > 0 && run1 > 0.0 {
                for i in 1..=half_t {
                    let s = run1 * (i as f64) / (half_t as f64);
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(s, 0.0, s, w_flight),
                        is_above_cut: i > cut_step,
                        step_index: i,
                    });
                }
            }

            // コーナー [run1..l] x [0..w_flight]
            match stair.corner_style {
                StairCornerStyle::Winder2Per90 => {
                    let step_idx = half_t + 1;
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run1, w_flight, l, 0.0),
                        is_above_cut: step_idx > cut_step,
                        step_index: step_idx,
                    });
                    min_winder_tread_at_300mm = Some(winder_tread_at_300mm(
                        std::f64::consts::FRAC_PI_4,
                        StairCornerStyle::Winder2Per90,
                        w_flight,
                    ));
                }
                StairCornerStyle::Winder3Per90 => {
                    let cx = run1 + WINDER3_CENTER_OFFSET_MM;
                    let cy = w_flight + WINDER3_CENTER_OFFSET_MM;
                    for (k, deg) in [30.0_f64, 60.0_f64].into_iter().enumerate() {
                        let rad = deg.to_radians();
                        let ex = (cx + (l - cx) * rad.cos()).min(l);
                        let ey = (cy - (cy) * rad.sin()).max(0.0);
                        let step_idx = half_t + 1 + k as u16;
                        tread_lines.push(StairTreadLine {
                            segment: frame.seg(run1, w_flight, ex, ey),
                            is_above_cut: step_idx > cut_step,
                            step_index: step_idx,
                        });
                    }
                    min_winder_tread_at_300mm = Some(winder_tread_at_300mm(
                        30.0_f64.to_radians(),
                        StairCornerStyle::Winder3Per90,
                        w_flight,
                    ));
                }
                _ => {
                    landing_polygons.push(frame.rect(run1, 0.0, l, w_flight));
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run1, 0.0, run1, w_flight),
                        is_above_cut: false,
                        step_index: half_t + 1,
                    });
                }
            }

            if rem_t > 0 && run2 > 0.0 {
                for i in 1..=rem_t {
                    let step_idx = half_t + consumed + i;
                    let t = w_flight + run2 * (i as f64) / (rem_t as f64);
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run1, t, l, t),
                        is_above_cut: true,
                        step_index: step_idx,
                    });
                }
            }

            cut_line = Some(frame.seg(run1 * 0.78, 0.0, run1 * 0.96, w_flight));
            walk_path = vec![
                frame.pt(run1 * 0.1, w_flight * 0.5),
                frame.pt(l - w_flight * 0.5, w_flight * 0.5),
                frame.pt(l - w_flight * 0.5, w * 0.92),
            ];
            lower_walk_path = vec![
                frame.pt(run1 * 0.1, w_flight * 0.5),
                frame.pt(run1 * 0.85, w_flight * 0.5),
            ];
            up_label_pos = frame.pt(run1 * 0.22, w_flight * 0.5);
            dn_label_pos = frame.pt(l - w_flight * 0.5, w * 0.82);
        }
        StairKind::UShaped => {
            let w_flight = w * 0.5;
            let run = (l - w_flight).max(0.0);
            straight_run_mm = (run * 2.0).round().max(0.0) as i64;

            // U字階段: 往路レーン [0..w_flight] が入口、復路レーン [w_flight..w] が出口
            entry_opening_edge = frame.seg(0.0, 0.0, 0.0, w_flight);
            exit_opening_edge = frame.seg(0.0, w_flight, 0.0, w);
            center_divider = Some(frame.seg(0.0, w_flight, run, w_flight));

            upper_guardrail_edges.push(frame.seg(0.0, 0.0, l, 0.0));
            upper_guardrail_edges.push(frame.seg(l, 0.0, l, w));
            upper_guardrail_edges.push(frame.seg(0.0, w, l, w));
            upper_guardrail_edges.push(frame.seg(0.0, 0.0, 0.0, w_flight));

            let half_t = straight_tread_count / 2;
            let rem_t = straight_tread_count.saturating_sub(half_t);

            if half_t > 0 && run > 0.0 {
                for i in 1..=half_t {
                    let s = run * (i as f64) / (half_t as f64);
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(s, 0.0, s, w_flight),
                        is_above_cut: false,
                        step_index: i,
                    });
                }
            }

            // 折り返し部 [run..l] x [0..w]
            match stair.corner_style {
                StairCornerStyle::SplitLanding2 => {
                    landing_polygons.push(frame.rect(run, 0.0, l, w_flight));
                    landing_polygons.push(frame.rect(run, w_flight, l, w));
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run, w_flight, l, w_flight),
                        is_above_cut: false,
                        step_index: half_t + 1,
                    });
                }
                StairCornerStyle::Winder2Per90 => {
                    let center_t = w_flight;
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run, center_t, l, 0.0),
                        is_above_cut: false,
                        step_index: half_t + 1,
                    });
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run, center_t, l, center_t),
                        is_above_cut: false,
                        step_index: half_t + 2,
                    });
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run, center_t, l, w),
                        is_above_cut: true,
                        step_index: half_t + 3,
                    });
                    min_winder_tread_at_300mm = Some(winder_tread_at_300mm(
                        std::f64::consts::FRAC_PI_4,
                        StairCornerStyle::Winder2Per90,
                        w_flight,
                    ));
                }
                StairCornerStyle::Winder3Per90 => {
                    let center_t = w_flight;
                    let offsets = [
                        (l, w_flight * 0.42),
                        (l, w_flight),
                        (l, w_flight * 1.58),
                        (run + (l - run) * 0.58, w),
                    ];
                    for (idx, (es, et)) in offsets.into_iter().enumerate() {
                        tread_lines.push(StairTreadLine {
                            segment: frame.seg(run, center_t, es, et),
                            is_above_cut: idx >= 2,
                            step_index: half_t + 1 + idx as u16,
                        });
                    }
                    min_winder_tread_at_300mm = Some(winder_tread_at_300mm(
                        30.0_f64.to_radians(),
                        StairCornerStyle::Winder3Per90,
                        w_flight,
                    ));
                }
                _ => {
                    landing_polygons.push(frame.rect(run, 0.0, l, w));
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(run, 0.0, run, w_flight),
                        is_above_cut: false,
                        step_index: half_t + 1,
                    });
                }
            }

            if rem_t > 0 && run > 0.0 {
                for i in 1..=rem_t {
                    let step_idx = half_t + consumed + i;
                    let s = run * (1.0 - (i as f64) / (rem_t as f64));
                    tread_lines.push(StairTreadLine {
                        segment: frame.seg(s, w_flight, s, w),
                        is_above_cut: true,
                        step_index: step_idx,
                    });
                }
            }

            cut_line = Some(frame.seg(run * 0.65, 0.0, run * 0.85, w_flight));
            walk_path = vec![
                frame.pt(run * 0.12, w_flight * 0.5),
                frame.pt(run + w_flight * 0.5, w_flight * 0.5),
                frame.pt(run + w_flight * 0.5, w_flight * 1.5),
                frame.pt(run * 0.12, w_flight * 1.5),
            ];
            lower_walk_path = vec![
                frame.pt(run * 0.12, w_flight * 0.5),
                frame.pt(run * 0.78, w_flight * 0.5),
            ];
            up_label_pos = frame.pt(run * 0.24, w_flight * 0.5);
            dn_label_pos = frame.pt(run * 0.24, w_flight * 1.5);
        }
    }

    StairGeometry2D {
        resolved_entry_side: entry,
        resolved_exit_side: exit,
        tread_lines,
        landing_polygons,
        walk_path,
        lower_walk_path,
        cut_line,
        up_label_pos,
        dn_label_pos,
        entry_opening_edge,
        exit_opening_edge,
        upper_guardrail_edges,
        center_divider,
        straight_run_mm,
        straight_tread_count,
        min_winder_tread_at_300mm,
    }
}

/// 階高・階段種別・フットプリント・コーナー構成から推奨寸法 `(step_count, riser_height, tread_depth)` を算出する。
pub fn recommended_stair_dimensions(
    floor_height: Mm,
    kind: StairKind,
    footprint: &[Point2],
    corner_style: StairCornerStyle,
) -> (u16, Mm, Mm) {
    let fh = floor_height.0.max(2_000);
    // 目標蹴上 190〜215mm（中央 205mm）
    let mut best_steps = ((fh as f64) / 205.0).round().clamp(10.0, 22.0) as u16;
    let mut best_diff = i64::MAX;
    for s in 12..=18u16 {
        let riser = (fh as f64 / s as f64).round() as i64;
        if (185..=220).contains(&riser) {
            let diff = (riser - 200).abs();
            if diff < best_diff {
                best_diff = diff;
                best_steps = s;
            }
        }
    }
    let riser_mm = (fh as f64 / best_steps as f64).round().clamp(150.0, 230.0) as i64;

    let dummy = Stair {
        id: hap_model::StairId::new_v4(),
        kind,
        footprint: footprint.to_vec(),
        width: Mm(910),
        step_count: best_steps,
        riser_height: Mm(riser_mm),
        tread_depth: Mm(220),
        from_floor: hap_model::FloorId::new_v4(),
        to_floor: hap_model::FloorId::new_v4(),
        entry_side: None,
        exit_side: None,
        turn_direction: StairTurnDirection::Clockwise,
        corner_style,
    };
    let geom = compute_stair_geometry(&dummy);
    let tread_mm = if geom.straight_tread_count > 0 && geom.straight_run_mm > 0 {
        (geom.straight_run_mm as f64 / geom.straight_tread_count as f64)
            .round()
            .clamp(150.0, 350.0) as i64
    } else {
        220
    };

    (best_steps, Mm(riser_mm), Mm(tread_mm))
}
