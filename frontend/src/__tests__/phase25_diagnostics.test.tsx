import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { BottomPanel } from "../layout/BottomPanel";
import { useUiStore } from "../store/uiStore";
import type { ViewModel } from "../api/types";

function makeMinimalViewModel(): ViewModel {
  return {
    floorplan: {
      floors: [],
      site: {
        boundary: [],
        north_azimuth_deg: 0,
        road_edges: [],
        regulations: {
          building_coverage_limit_percent: 60,
          floor_area_ratio_limit_percent: 200,
          max_height: null,
          north_slant: null,
        },
        is_locked: false,
      },
      roof: {
        kind: "gable",
        pitch_ratio_tenths: 4,
        eaves_overhang_mm: 500,
        ridge_elevation_mm: 7500,
        material_ref_id: null,
        is_locked: false,
      },
      building_footprint_offset: { x: 0, y: 0 },
    },
    properties: {
      project_name: "Test House",
      revision: 1,
      module_grid: { kind: "shaku910" },
      construction_method: "wood_post_and_beam",
      site_locked: false,
      roof_locked: false,
      can_undo: false,
      can_redo: false,
      is_dirty: false,
      current_file_path: null,
      active_floor_id: null,
      selection: { kind: "none" },
      selected_properties: null,
    },
    diagnostics: {
      report: {
        diagnostics: [],
      },
      explanations: {},
    },
    estimate: {
      summary: null,
    },
    pending_ai_diff: null,
    ai_state: { state: "idle" },
    ai_settings: {
      active_profile_id: null,
      profiles: [],
      registered_secret_keys: [],
      max_retries: 2,
      reviewer_enabled: false,
      reviewer_profile_id: null,
      reviewer_max_rounds: 1,
    },
    configured_secret_keys: [],
    last_ai_trace: {
      run_id: "run-25",
      provider_id: "antigravity",
      model_name: "gemini-helium-medium",
      prompt_version: "core-v2",
      tool_calls: ["ask_user_questions"],
      retry_count: 1,
      validation_reports: [],
      token_usage: { input_tokens: 400, output_tokens: 180 },
      stop_reason: "ask_user_questions",
      latency_ms: 3200,
    },
    ai_chat_history: [],
    active_session_id: "default",
    ai_sessions: [],
    vault_status: "os_master_key",
  };
}

describe("Phase 25: BottomPanel diagnostic export buttons", () => {
  it("renders export and copy buttons in AIトレース tab and invokes handlers", async () => {
    useUiStore.getState().setBottomPanelTab("ai_trace");
    const onExport = vi.fn();
    const onCopy = vi.fn();
    const user = userEvent.setup();

    render(
      <BottomPanel
        viewModel={makeMinimalViewModel()}
        onJumpToDiagnostic={vi.fn()}
        onExportDiagnostics={onExport}
        onCopyDiagnostics={onCopy}
      />,
    );

    const saveBtn = screen.getByRole("button", { name: "診断ログを保存 (.json)" });
    const copyBtn = screen.getByRole("button", { name: "診断JSONをコピー" });
    await user.click(saveBtn);
    await user.click(copyBtn);

    expect(onExport).toHaveBeenCalledTimes(1);
    expect(onCopy).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/run-25/)).toBeTruthy();
  });
});
