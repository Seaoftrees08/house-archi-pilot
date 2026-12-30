pub mod document;
pub mod error;
pub mod fixtures;
pub mod id;
pub mod intake;
pub mod invariants;
pub mod lock;
pub mod site;
pub mod units;

pub use document::{
    ALL_DESIGN_PRINCIPLE_AXES, AiActivityItem, AiActivityKind, AiActivityStatus,
    AiChatMessageRecord, AiSessionRecord, Building, CardinalSide, CirculationGoalPriority,
    CirculationPreferences, CirculationTemplateId, Column, ColumnKind, ConstructionMethod,
    DesignBrief, DesignPrincipleAxis, EstimateGrade, EstimateProfile, Fixture, FixtureSpec, Floor,
    FurnitureGuideKind, KitchenLayout, LifestyleCirculationGoal, MAX_AI_ACTIVITIES_PER_MESSAGE,
    MAX_AI_ACTIVITY_BADGE_CHARS, MAX_AI_ACTIVITY_DETAIL_CHARS, MAX_AI_ACTIVITY_SUMMARY_CHARS,
    MAX_DESIGN_BRIEF_AVOIDS, MAX_DESIGN_BRIEF_ITEM_CHARS, MAX_DESIGN_BRIEF_ITEMS,
    MAX_DESIGN_BRIEF_MUST_HAVES, MAX_DESIGN_BRIEF_TRADEOFF_CHARS, MAX_WEB_CITATION_SNIPPET_CHARS,
    MAX_WEB_CITATION_TITLE_CHARS, MAX_WEB_CITATION_URL_CHARS, MAX_WEB_CITATIONS_PER_MESSAGE,
    Opening, OpeningKind, OpeningSemanticRole, ProjectDocument, ProjectMetadata, QuestionCard,
    QuestionOption, Roof, RoofKind, Room, RoomKind, SCHEMA_VERSION, Stair, StairCornerStyle,
    StairKind, StairTurnDirection, StoredBlueprintSnapshot, SwingDirection, SwingSide,
    ThinkingEffort, ToiletStyle, VanityStyle, Wall, WallRole, WebCitation, clamp_ai_activities,
    clamp_ai_activity_item, clamp_web_citations,
};
pub use error::CoreError;
pub use id::{
    ColumnId, FixtureId, FloorId, MaterialRefId, OpeningId, PluginId, ProjectId, RoomId, StairId,
    WallId,
};
pub use intake::{
    ALL_EVALUATION_CATEGORIES, AreaUnit, AreaValue, CirculationRequestValue, EvaluationCategory,
    FurnitureDimMm, HandoverOpenItem, IntakeAnswer, IntakeAnswerStatus, IntakeGenerationSnapshot,
    IntakeSiteMode, IntakeSource, IntakeValue, OpenItemOwner, ProjectIntake, RequirementItem,
    RequirementPolarity, RequirementPredicate, RequirementPriority, RequirementTimeScope,
    RoomRequestValue,
};
pub use lock::{
    LockSet, LockTarget, ResolvedLocks, point_on_polygon_boundary, wall_touches_room_boundary,
};
pub use site::{RoadEdge, Site, SiteRegulations, SlantLimit};
pub use units::{Mm, ModuleGrid, Point2, Point3, SQM_PER_TSUBO};
