import { create } from "zustand";
import type {
  AiActivityItem,
  CardinalSide,
  ColumnKind,
  OpeningKind,
  Point2,
  RoomKind,
  StairCornerStyle,
  StairKind,
  StairTurnDirection,
  WallRole,
} from "../api/types";

export type ActiveTool =
  | "select"
  | "draw_room"
  | "draw_wall"
  | "place_opening"
  | "place_column"
  | "place_stair";

export type MainTab = "floorplan" | "site";
export type AreaUnit = "tatami" | "m2" | "tsubo";
export type LeftSidebarTab = "outline" | "palette" | "brief";
export type RightSidebarTab = "ai_chat" | "properties";
export type BottomPanelTab = "diagnostics" | "ai_trace";

export interface RoomPreset {
  name: string;
  kind: RoomKind;
  is_void: boolean;
}

export interface WallPreset {
  role: WallRole;
  is_load_bearing: boolean;
  thickness: number;
}

export interface StairPreset {
  kind: StairKind;
  cornerStyle: StairCornerStyle;
  entrySide: CardinalSide | null;
  turnDirection: StairTurnDirection;
  createVoidOnToFloor: boolean;
}

export interface ViewportState {
  centerMm: Point2;
  pxPerMm: number;
  widthPx: number;
  heightPx: number;
}

export type GhostPreview =
  | { kind: "none" }
  | { kind: "wall"; start: Point2; end: Point2 }
  | { kind: "room"; start: Point2; end: Point2 }
  | { kind: "stair"; start: Point2; end: Point2 }
  | { kind: "move_room"; roomId: string; deltaMm: Point2 }
  | { kind: "resize_room"; roomId: string; polygon: Point2[] }
  | { kind: "resize_wall"; wallId: string; start: Point2; end: Point2 };

interface UiState {
  activeTool: ActiveTool;
  activeMainTab: MainTab;
  leftSidebarOpen: boolean;
  leftSidebarTab: LeftSidebarTab;
  leftSidebarWidthPx: number;
  rightSidebarOpen: boolean;
  rightSidebarTab: RightSidebarTab;
  rightSidebarWidthPx: number;
  bottomPanelOpen: boolean;
  bottomPanelTab: BottomPanelTab;
  bottomPanelHeightPx: number;
  settingsOpen: boolean;
  gridSnapEnabled: boolean;
  areaUnit: AreaUnit;
  viewport: ViewportState;
  ghostPreview: GhostPreview;
  highlightedTargetId: string | null;
  statusMessage: string | null;
  roomPreset: RoomPreset;
  includeWallsOnRoomDraw: boolean;
  wallPreset: WallPreset;
  openingPreset: OpeningKind;
  columnPreset: ColumnKind;
  stairPreset: StairPreset;
  previewFloorId: string | null;
  diffPreviewMode: "after" | "before";
  showUnderlay: boolean;
  showDimensions: boolean;
  showCirculation: boolean;
  showFixtures: boolean;
  showFurnitureGuides: boolean;
  aiActivitiesBySession: Record<string, AiActivityItem[]>;

  setActiveTool: (tool: ActiveTool) => void;
  setActiveMainTab: (tab: MainTab) => void;
  setLeftSidebarOpen: (open: boolean) => void;
  setLeftSidebarTab: (tab: LeftSidebarTab) => void;
  setLeftSidebarWidthPx: (width: number) => void;
  setRightSidebarOpen: (open: boolean) => void;
  setRightSidebarTab: (tab: RightSidebarTab) => void;
  setRightSidebarWidthPx: (width: number) => void;
  setBottomPanelOpen: (open: boolean) => void;
  setBottomPanelTab: (tab: BottomPanelTab) => void;
  setBottomPanelHeightPx: (height: number) => void;
  setSettingsOpen: (open: boolean) => void;
  setGridSnapEnabled: (enabled: boolean) => void;
  setAreaUnit: (unit: AreaUnit) => void;
  setViewport: (patch: Partial<ViewportState>) => void;
  panToMm: (center: Point2) => void;
  setGhostPreview: (ghost: GhostPreview) => void;
  setHighlightedTargetId: (id: string | null) => void;
  setStatusMessage: (msg: string | null) => void;
  setRoomPreset: (preset: RoomPreset) => void;
  setIncludeWallsOnRoomDraw: (include: boolean) => void;
  setWallPreset: (preset: WallPreset) => void;
  setOpeningPreset: (kind: OpeningKind) => void;
  setColumnPreset: (kind: ColumnKind) => void;
  setStairPreset: (preset: StairPreset) => void;
  setPreviewFloorId: (floorId: string | null) => void;
  setDiffPreviewMode: (mode: "after" | "before") => void;
  setShowUnderlay: (show: boolean) => void;
  setShowDimensions: (show: boolean) => void;
  setShowCirculation: (show: boolean) => void;
  setShowFixtures: (show: boolean) => void;
  setShowFurnitureGuides: (show: boolean) => void;
  upsertAiActivity: (item: AiActivityItem, sessionId?: string) => void;
  clearAiActivities: (sessionId?: string) => void;
}

export const INITIAL_VIEWPORT: ViewportState = {
  centerMm: { x: 4550, y: 4550 },
  pxPerMm: 0.055,
  widthPx: 900,
  heightPx: 600,
};

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.round(v)));
}

export const useUiStore = create<UiState>((set) => ({
  activeTool: "select",
  activeMainTab: "floorplan",
  leftSidebarOpen: true,
  leftSidebarTab: "palette",
  leftSidebarWidthPx: 240,
  rightSidebarOpen: true,
  rightSidebarTab: "ai_chat",
  rightSidebarWidthPx: 320,
  bottomPanelOpen: true,
  bottomPanelTab: "diagnostics",
  bottomPanelHeightPx: 170,
  settingsOpen: false,
  gridSnapEnabled: true,
  areaUnit: "tatami",
  viewport: INITIAL_VIEWPORT,
  ghostPreview: { kind: "none" },
  highlightedTargetId: null,
  statusMessage: null,
  roomPreset: { name: "LDK", kind: "living", is_void: false },
  includeWallsOnRoomDraw: true,
  wallPreset: {
    role: "interior_partition",
    is_load_bearing: false,
    thickness: 120,
  },
  openingPreset: "hinged_door",
  columnPreset: "post",
  stairPreset: {
    kind: "straight",
    cornerStyle: "flat_landing",
    entrySide: null,
    turnDirection: "clockwise",
    createVoidOnToFloor: true,
  },
  previewFloorId: null,
  diffPreviewMode: "after",
  showUnderlay: false,
  showDimensions: true,
  showCirculation: false,
  showFixtures: true,
  showFurnitureGuides: true,
  aiActivitiesBySession: {},

  setActiveTool: (activeTool) => set({ activeTool }),
  setActiveMainTab: (activeMainTab) => set({ activeMainTab }),
  setLeftSidebarOpen: (leftSidebarOpen) => set({ leftSidebarOpen }),
  setLeftSidebarTab: (leftSidebarTab) => set({ leftSidebarTab }),
  setLeftSidebarWidthPx: (w) =>
    set({ leftSidebarWidthPx: clamp(w, 180, 420) }),
  setRightSidebarOpen: (rightSidebarOpen) => set({ rightSidebarOpen }),
  setRightSidebarTab: (rightSidebarTab) => set({ rightSidebarTab }),
  setRightSidebarWidthPx: (w) =>
    set({ rightSidebarWidthPx: clamp(w, 240, 520) }),
  setBottomPanelOpen: (bottomPanelOpen) => set({ bottomPanelOpen }),
  setBottomPanelTab: (bottomPanelTab) => set({ bottomPanelTab }),
  setBottomPanelHeightPx: (h) =>
    set({ bottomPanelHeightPx: clamp(h, 90, 380) }),
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
  setGridSnapEnabled: (gridSnapEnabled) => set({ gridSnapEnabled }),
  setAreaUnit: (areaUnit) => set({ areaUnit }),
  setViewport: (patch) =>
    set((s) => ({ viewport: { ...s.viewport, ...patch } })),
  panToMm: (centerMm) =>
    set((s) => ({ viewport: { ...s.viewport, centerMm } })),
  setGhostPreview: (ghostPreview) => set({ ghostPreview }),
  setHighlightedTargetId: (highlightedTargetId) => set({ highlightedTargetId }),
  setStatusMessage: (statusMessage) => set({ statusMessage }),
  setRoomPreset: (roomPreset) => set({ roomPreset }),
  setIncludeWallsOnRoomDraw: (includeWallsOnRoomDraw) =>
    set({ includeWallsOnRoomDraw }),
  setWallPreset: (wallPreset) => set({ wallPreset }),
  setOpeningPreset: (openingPreset) => set({ openingPreset }),
  setColumnPreset: (columnPreset) => set({ columnPreset }),
  setStairPreset: (stairPreset) => set({ stairPreset }),
  setPreviewFloorId: (previewFloorId) => set({ previewFloorId }),
  setDiffPreviewMode: (diffPreviewMode) => set({ diffPreviewMode }),
  setShowUnderlay: (showUnderlay) => set({ showUnderlay }),
  setShowDimensions: (showDimensions) => set({ showDimensions }),
  setShowCirculation: (showCirculation) => set({ showCirculation }),
  setShowFixtures: (showFixtures) => set({ showFixtures }),
  setShowFurnitureGuides: (showFurnitureGuides) => set({ showFurnitureGuides }),
  upsertAiActivity: (item, sessionId = "default") =>
    set((s) => {
      const prev = s.aiActivitiesBySession[sessionId] ?? [];
      const idx = prev.findIndex((x) => x.id === item.id);
      const nextList =
        idx >= 0
          ? prev.map((x, i) => (i === idx ? item : x))
          : [...prev, item];
      return {
        aiActivitiesBySession: {
          ...s.aiActivitiesBySession,
          [sessionId]: nextList,
        },
      };
    }),
  clearAiActivities: (sessionId) =>
    set((s) => {
      if (!sessionId) return { aiActivitiesBySession: {} };
      const next = { ...s.aiActivitiesBySession };
      delete next[sessionId];
      return { aiActivitiesBySession: next };
    }),
}));
