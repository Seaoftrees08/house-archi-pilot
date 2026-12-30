import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { IntakeConditionsPanel } from "../panels/IntakeConditionsPanel";
import type { ProjectIntake, ViewModel } from "../api/types";

function makeViewModel(overrides?: Partial<ViewModel>): ViewModel {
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
      project_name: "テスト邸",
      revision: 3,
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
    diagnostics: { report: { diagnostics: [] }, explanations: {} },
    estimate: { summary: null },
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
    last_ai_trace: null,
    ai_chat_history: [],
    active_session_id: "default",
    ai_sessions: [],
    vault_status: "os_master_key",
    intake: null,
    intake_draft: null,
    ...overrides,
  };
}

describe("IntakeConditionsPanel", () => {
  it("toggles detail checklist checkbox ON and OFF properly", async () => {
    const user = userEvent.setup();
    const onSaveDraft = vi.fn();

    render(
      <IntakeConditionsPanel
        viewModel={makeViewModel()}
        onSaveDraft={onSaveDraft}
      />,
    );

    await user.click(screen.getByRole("button", { name: "任意の詳細チェックリストを開く" }));
    const checkbox = screen.getByLabelText("土地あり（周辺建物・眺望・騒音・高低差）") as HTMLInputElement;
    expect(checkbox.checked).toBe(false);

    await user.click(checkbox);
    expect(checkbox.checked).toBe(true);

    await user.click(checkbox);
    expect(checkbox.checked).toBe(false);

    await user.click(screen.getByRole("button", { name: "保存して中断" }));
    expect(onSaveDraft).toHaveBeenCalledTimes(1);
    const saved = onSaveDraft.mock.calls[0][0] as ProjectIntake;
    const d1 = saved.answers.find((a) => a.question_id === "D1");
    expect(d1?.status).toBe("not_applicable");
  });

  it("invokes save/resume/discard/approve callbacks and syncs draft on viewModel change", async () => {
    const user = userEvent.setup();
    const onSaveDraft = vi.fn();
    const onResumeDraft = vi.fn();
    const onDiscardDraft = vi.fn();
    const onApproveRequirements = vi.fn();

    const { rerender } = render(
      <IntakeConditionsPanel
        viewModel={makeViewModel()}
        onSaveDraft={onSaveDraft}
        onResumeDraft={onResumeDraft}
        onDiscardDraft={onDiscardDraft}
        onApproveRequirements={onApproveRequirements}
      />,
    );

    await user.click(screen.getByRole("button", { name: "下書きを再開" }));
    await user.click(screen.getByRole("button", { name: "下書きを破棄" }));
    expect(onResumeDraft).toHaveBeenCalledTimes(1);
    expect(onDiscardDraft).toHaveBeenCalledTimes(1);

    const resumedDraft: ProjectIntake = {
      requirements_version: 2,
      site_mode: "provisional",
      answers: [
        {
          answer_id: "ans-B1-main",
          question_id: "B1",
          instance_id: null,
          status: "answered",
          priority: "must",
          polarity: "affirm",
          value: { kind: "none" },
          free_text: "朝の光が入るLDK",
          source: "client",
          confirmed: false,
        },
      ],
      requirements: [],
      assumptions: [],
      open_items: [],
    };

    rerender(
      <IntakeConditionsPanel
        viewModel={makeViewModel({ intake_draft: resumedDraft })}
        onSaveDraft={onSaveDraft}
        onResumeDraft={onResumeDraft}
        onDiscardDraft={onDiscardDraft}
        onApproveRequirements={onApproveRequirements}
      />,
    );

    expect(screen.getByLabelText("B1 自由記述")).toHaveProperty("value", "朝の光が入るLDK");
    await user.click(screen.getByRole("button", { name: "条件の確認・承認" }));
    await user.click(screen.getByRole("button", { name: "要件を一括承認（図面承認とは別操作）" }));
    expect(onApproveRequirements).toHaveBeenCalledWith(3, resumedDraft);
  });
});
