import { create } from "zustand";
import type { Point2 } from "../api/types";

export type ActiveTool =
  | "select"
  | "draw_room"
  | "draw_wall"
  | "place_opening"
  | "place_column";

export type MainTab = "floorplan" | "site";
export type RightSidebarTab = "ai_chat" | "properties";
export type BottomPanelTab = "diagnostics" | "ai_trace";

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
  | { kind: "move_room"; roomId: string; deltaMm: Point2 };

interface UiState {
  activeTool: ActiveTool;
  activeMainTab: MainTab;
  rightSidebarTab: RightSidebarTab;
  bottomPanelTab: BottomPanelTab;
  settingsOpen: boolean;
  gridSnapEnabled: boolean;
  viewport: ViewportState;
  ghostPreview: GhostPreview;
  highlightedTargetId: string | null;
  statusMessage: string | null;

  setActiveTool: (tool: ActiveTool) => void;
  setActiveMainTab: (tab: MainTab) => void;
  setRightSidebarTab: (tab: RightSidebarTab) => void;
  setBottomPanelTab: (tab: BottomPanelTab) => void;
  setSettingsOpen: (open: boolean) => void;
  setGridSnapEnabled: (enabled: boolean) => void;
  setViewport: (patch: Partial<ViewportState>) => void;
  panToMm: (center: Point2) => void;
  setGhostPreview: (ghost: GhostPreview) => void;
  setHighlightedTargetId: (id: string | null) => void;
  setStatusMessage: (msg: string | null) => void;
}

export const INITIAL_VIEWPORT: ViewportState = {
  centerMm: { x: 4550, y: 4550 },
  pxPerMm: 0.055,
  widthPx: 900,
  heightPx: 600,
};

export const useUiStore = create<UiState>((set) => ({
  activeTool: "select",
  activeMainTab: "floorplan",
  rightSidebarTab: "ai_chat",
  bottomPanelTab: "diagnostics",
  settingsOpen: false,
  gridSnapEnabled: true,
  viewport: INITIAL_VIEWPORT,
  ghostPreview: { kind: "none" },
  highlightedTargetId: null,
  statusMessage: null,

  setActiveTool: (activeTool) => set({ activeTool }),
  setActiveMainTab: (activeMainTab) => set({ activeMainTab }),
  setRightSidebarTab: (rightSidebarTab) => set({ rightSidebarTab }),
  setBottomPanelTab: (bottomPanelTab) => set({ bottomPanelTab }),
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
  setGridSnapEnabled: (gridSnapEnabled) => set({ gridSnapEnabled }),
  setViewport: (patch) =>
    set((s) => ({ viewport: { ...s.viewport, ...patch } })),
  panToMm: (centerMm) =>
    set((s) => ({ viewport: { ...s.viewport, centerMm } })),
  setGhostPreview: (ghostPreview) => set({ ghostPreview }),
  setHighlightedTargetId: (highlightedTargetId) => set({ highlightedTargetId }),
  setStatusMessage: (statusMessage) => set({ statusMessage }),
}));
