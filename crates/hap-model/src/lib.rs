pub mod document;
pub mod error;
pub mod fixtures;
pub mod id;
pub mod invariants;
pub mod lock;
pub mod site;
pub mod units;

pub use document::{
    AiChatMessageRecord, AiSessionRecord, Building, Column, ColumnKind, ConstructionMethod,
    EstimateGrade, EstimateProfile, Floor, Opening, OpeningKind, ProjectDocument, ProjectMetadata,
    QuestionCard, QuestionOption, Roof, RoofKind, Room, RoomKind, SCHEMA_VERSION, Stair, StairKind,
    SwingDirection, SwingSide, ThinkingEffort, Wall, WallRole,
};
pub use error::CoreError;
pub use id::{
    ColumnId, FloorId, MaterialRefId, OpeningId, PluginId, ProjectId, RoomId, StairId, WallId,
};
pub use lock::{
    LockSet, LockTarget, ResolvedLocks, point_on_polygon_boundary, wall_touches_room_boundary,
};
pub use site::{RoadEdge, Site, SiteRegulations, SlantLimit};
pub use units::{Mm, ModuleGrid, Point2, Point3, SQM_PER_TSUBO};
