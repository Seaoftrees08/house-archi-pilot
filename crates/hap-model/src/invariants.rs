use std::collections::BTreeSet;

use crate::{
    ALL_DESIGN_PRINCIPLE_AXES, ColumnId, CoreError, DesignPrincipleAxis, FixtureId, FloorId,
    MAX_DESIGN_BRIEF_AVOIDS, MAX_DESIGN_BRIEF_ITEM_CHARS, MAX_DESIGN_BRIEF_MUST_HAVES,
    MAX_DESIGN_BRIEF_TRADEOFF_CHARS, ModuleGrid, OpeningId, ProjectDocument, RoofKind, RoomId,
    StairId, WallId,
};

impl ProjectDocument {
    /// データモデルの型不変条件（正値寸法・必須文字列・係数範囲・階昇順・全ID一意性など）を検証する。
    pub fn validate_invariants(&self) -> Result<(), CoreError> {
        if self.schema_version == 0 {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-101",
                message: "schema_version must be >= 1".to_string(),
            });
        }
        if self.metadata.name.trim().is_empty() {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-102",
                message: "project metadata.name must not be empty".to_string(),
            });
        }
        let factor = self.metadata.estimate_profile.void_area_factor;
        if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-103",
                message: format!("void_area_factor must be in [0.0, 1.0], got {factor}"),
            });
        }

        self.site.validate_scalars()?;

        if let ModuleGrid::Custom { pitch } = self.building.module_grid
            && pitch.0 <= 0
        {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-104",
                message: format!("custom module_grid pitch must be > 0, got {}", pitch.0),
            });
        }

        let roof = &self.building.roof;
        if roof.eaves_overhang.0 < 0 {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-105",
                message: format!(
                    "roof eaves_overhang must be >= 0, got {}",
                    roof.eaves_overhang.0
                ),
            });
        }
        if roof.ridge_elevation.0 <= 0 {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-106",
                message: format!(
                    "roof ridge_elevation must be > 0, got {}",
                    roof.ridge_elevation.0
                ),
            });
        }
        if roof.kind == RoofKind::Flat && roof.pitch_ratio_tenths != 0 {
            return Err(CoreError::InvariantViolation {
                code: "HAP-MODEL-107",
                message: format!(
                    "flat roof pitch_ratio_tenths must be 0, got {}",
                    roof.pitch_ratio_tenths
                ),
            });
        }

        // 階の floor_index 狭義昇順チェック
        for pair in self.building.floors.windows(2) {
            if pair[0].floor_index >= pair[1].floor_index {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-119",
                    message: format!(
                        "floors must be strictly sorted by floor_index ascending ({} >= {})",
                        pair[0].floor_index, pair[1].floor_index
                    ),
                });
            }
        }

        let mut seen_floors: BTreeSet<FloorId> = BTreeSet::new();
        let mut seen_rooms: BTreeSet<RoomId> = BTreeSet::new();
        let mut seen_walls: BTreeSet<WallId> = BTreeSet::new();
        let mut seen_columns: BTreeSet<ColumnId> = BTreeSet::new();
        let mut seen_openings: BTreeSet<OpeningId> = BTreeSet::new();
        let mut seen_stairs: BTreeSet<StairId> = BTreeSet::new();
        let mut seen_fixtures: BTreeSet<FixtureId> = BTreeSet::new();

        for floor in &self.building.floors {
            if !seen_floors.insert(floor.id) {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-120",
                    message: format!("duplicate floor id {}", floor.id),
                });
            }
            if floor.name.trim().is_empty() {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-108",
                    message: "floor name must not be empty".to_string(),
                });
            }
            if floor.floor_height.0 <= 0 {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-109",
                    message: format!("floor_height must be > 0, got {}", floor.floor_height.0),
                });
            }
            if floor.default_ceiling_height.0 <= 0
                || floor.default_ceiling_height > floor.floor_height
            {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-110",
                    message: format!(
                        "default_ceiling_height ({}) must be in (0, {}]",
                        floor.default_ceiling_height.0, floor.floor_height.0
                    ),
                });
            }

            for room in &floor.rooms {
                if !seen_rooms.insert(room.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate room id {}", room.id),
                    });
                }
                if room.name.trim().is_empty() {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-111",
                        message: "room name must not be empty".to_string(),
                    });
                }
                if room.polygon.len() < 3 {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-112",
                        message: format!(
                            "room '{}' polygon must have >= 3 vertices, got {}",
                            room.name,
                            room.polygon.len()
                        ),
                    });
                }
                if let Some(ch) = room.ceiling_height_override
                    && (ch.0 <= 0 || ch > floor.floor_height)
                {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-113",
                        message: format!(
                            "room '{}' ceiling_height_override ({}) must be in (0, {}]",
                            room.name, ch.0, floor.floor_height.0
                        ),
                    });
                }
            }

            for wall in &floor.walls {
                if !seen_walls.insert(wall.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate wall id {}", wall.id),
                    });
                }
                if wall.start == wall.end {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-114",
                        message: format!("wall {} has zero length (start == end)", wall.id),
                    });
                }
                if wall.thickness.0 <= 0 || wall.height.0 <= 0 {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-115",
                        message: format!("wall {} thickness and height must be > 0", wall.id),
                    });
                }
            }

            for col in &floor.columns {
                if !seen_columns.insert(col.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate column id {}", col.id),
                    });
                }
                if col.width.0 <= 0 || col.depth.0 <= 0 {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-116",
                        message: format!("column {} dimensions must be > 0", col.id),
                    });
                }
            }

            for opening in &floor.openings {
                if !seen_openings.insert(opening.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate opening id {}", opening.id),
                    });
                }
                if opening.offset_from_start.0 < 0
                    || opening.width.0 <= 0
                    || opening.height.0 <= 0
                    || opening.sill_height.0 < 0
                {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-117",
                        message: format!(
                            "opening {} has invalid negative/zero dimension",
                            opening.id
                        ),
                    });
                }
            }

            for stair in &floor.stairs {
                if !seen_stairs.insert(stair.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate stair id {}", stair.id),
                    });
                }
                if stair.footprint.len() < 3
                    || stair.width.0 <= 0
                    || stair.step_count == 0
                    || stair.riser_height.0 <= 0
                    || stair.tread_depth.0 <= 0
                {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-118",
                        message: format!("stair {} has invalid geometry/dimensions", stair.id),
                    });
                }
            }

            for fixture in &floor.fixtures {
                if !seen_fixtures.insert(fixture.id) {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-120",
                        message: format!("duplicate fixture id {}", fixture.id),
                    });
                }
                if fixture.width.0 <= 0 || fixture.depth.0 <= 0 || fixture.height.0 <= 0 {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-119",
                        message: format!("fixture {} has non-positive dimensions", fixture.id),
                    });
                }
                if let Some(rid) = fixture.room_id
                    && !floor.rooms.iter().any(|r| r.id == rid)
                {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-119",
                        message: format!(
                            "fixture {} references missing room {} on floor {}",
                            fixture.id, rid, floor.id
                        ),
                    });
                }
            }
        }

        if let Some(brief) = &self.design_brief {
            let unique: BTreeSet<DesignPrincipleAxis> =
                brief.priority_ranking.iter().copied().collect();
            if brief.priority_ranking.len() != ALL_DESIGN_PRINCIPLE_AXES.len()
                || unique.len() != ALL_DESIGN_PRINCIPLE_AXES.len()
            {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-130",
                    message: format!(
                        "design_brief.priority_ranking must contain all {} unique axes, got {} items ({} unique)",
                        ALL_DESIGN_PRINCIPLE_AXES.len(),
                        brief.priority_ranking.len(),
                        unique.len()
                    ),
                });
            }
            if brief.must_haves.len() > MAX_DESIGN_BRIEF_MUST_HAVES {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!(
                        "design_brief.must_haves must have <= {MAX_DESIGN_BRIEF_MUST_HAVES} items, got {}",
                        brief.must_haves.len()
                    ),
                });
            }
            if let Some(bad) = brief
                .must_haves
                .iter()
                .find(|s| s.chars().count() > MAX_DESIGN_BRIEF_ITEM_CHARS)
            {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!(
                        "design_brief.must_haves item exceeds {MAX_DESIGN_BRIEF_ITEM_CHARS} chars: {}",
                        bad.chars().count()
                    ),
                });
            }
            if brief.avoid_list.len() > MAX_DESIGN_BRIEF_AVOIDS {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!(
                        "design_brief.avoid_list must have <= {MAX_DESIGN_BRIEF_AVOIDS} items, got {}",
                        brief.avoid_list.len()
                    ),
                });
            }
            if let Some(bad) = brief
                .avoid_list
                .iter()
                .find(|s| s.chars().count() > MAX_DESIGN_BRIEF_ITEM_CHARS)
            {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!(
                        "design_brief.avoid_list item exceeds {MAX_DESIGN_BRIEF_ITEM_CHARS} chars: {}",
                        bad.chars().count()
                    ),
                });
            }
            if brief.tradeoff_summary.chars().count() > MAX_DESIGN_BRIEF_TRADEOFF_CHARS {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!(
                        "design_brief.tradeoff_summary exceeds {MAX_DESIGN_BRIEF_TRADEOFF_CHARS} chars: {}",
                        brief.tradeoff_summary.chars().count()
                    ),
                });
            }
        }

        if let Some(intake) = &self.intake {
            intake.validate_invariants()?;
        }

        Ok(())
    }
}
