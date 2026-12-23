import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { AiSettings, PatchBatch, PendingAiDiffViewModel } from "../api/types";
import { ALL_DESIGN_PRINCIPLE_AXES } from "../api/types";
import { AiDiffPreviewCard } from "../panels/AiDiffPreviewCard";
import { AiSettingsModal } from "../panels/AiSettingsModal";
import { DesignBriefPanel } from "../panels/DesignBriefPanel";
import { useUiStore } from "../store/uiStore";

describe("Phase 1.5b: DesignBrief & Reviewer AI UI", () => {
  beforeEach(() => {
    useUiStore.setState({
      activeTool: "select",
      activeMainTab: "floorplan",
      leftSidebarOpen: true,
      leftSidebarTab: "brief",
      rightSidebarOpen: true,
      rightSidebarTab: "ai_chat",
      bottomPanelOpen: true,
      bottomPanelTab: "diagnostics",
      settingsOpen: false,
      aiActivitiesBySession: {},
    });
  });

  it("T-21-06: ワンショットプリセット押下で7軸配列を更新し、続けて↑↓ボタンで個別順位変更できる", () => {
    const applied: PatchBatch[] = [];
    let vm = createDefaultMockViewModel("Brief UI");
    vm.quality_score = {
      total: 84,
      axis_scores: {
        structure_cost: 92,
        storage_first: 70,
        daily_circulation: 80,
        zoning_acoustics: 85,
        passive_site: 78,
        spatial_comfort: 82,
        future_flexibility: 55,
      },
      deductions: [{ rule_id: "SCORE-HALLWAY", points: 3, reason: "廊下やや広め" }],
    };

    const { rerender } = render(
      <DesignBriefPanel
        viewModel={vm}
        onApplyHumanPatch={(batch) => {
          applied.push(batch);
          const op = batch.operations[0];
          if (op.op === "update_design_brief") {
            vm = { ...vm, design_brief: op.brief };
          }
        }}
      />,
    );

    expect(screen.getByText("84 / 100")).toBeInTheDocument();

    // 1. ワンショットプリセット「家事ラク回遊重視」押下
    fireEvent.click(screen.getByRole("button", { name: "家事ラク回遊重視" }));
    expect(applied).toHaveLength(1);
    const firstOp = applied[0].operations[0];
    expect(firstOp.op).toBe("update_design_brief");
    if (firstOp.op === "update_design_brief" && firstOp.brief) {
      expect(firstOp.brief.priority_ranking[0]).toBe("daily_circulation");
      expect(firstOp.brief.priority_ranking[1]).toBe("storage_first");
      expect(firstOp.brief.priority_ranking).toHaveLength(7);
    }

    // 2. 更新済み vm を再描画し、2位「適所収納先行」を↑で1位へ上げる
    rerender(
      <DesignBriefPanel
        viewModel={vm}
        onApplyHumanPatch={(batch) => {
          applied.push(batch);
        }}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "適所収納先行を上げる" }));
    expect(applied).toHaveLength(2);
    const secondOp = applied[1].operations[0];
    if (secondOp.op === "update_design_brief" && secondOp.brief) {
      expect(secondOp.brief.priority_ranking[0]).toBe("storage_first");
      expect(secondOp.brief.priority_ranking[1]).toBe("daily_circulation");
    }
  });

  it("T-21-07: 間取り差分カードのレビューボタンで requestAiReview のみ発行され、DesignBrief単独カードでは非表示", async () => {
    const vm = createDefaultMockViewModel("Review UI");
    vm.ai_settings.profiles.push({
      id: "rev-profile",
      kind: "open_ai",
      display_name: "Reviewer",
      model_name: "gpt-5",
      endpoint_url: null,
      cli_command: null,
      cli_args: [],
      secret_ref: null,
      timeout_secs: 60,
    });
    vm.ai_settings.reviewer_profile_id = "rev-profile";
    const pending: PendingAiDiffViewModel = {
      run_id: "run-1",
      base_revision: 0,
      idempotency_key: "idem-1",
      rationale: "LDK追加案",
      operations: [
        {
          op: "remove_room",
          floor_id: vm.floorplan.floors[0].id,
          room_id: "r1",
        },
      ],
    };
    vm.pending_ai_diff = pending;
    vm.ai_sessions[0].pending_ai_diff = pending;
    vm.ai_sessions[0].has_pending_diff = true;
    vm.ai_sessions[0].ai_state = { state: "idle" };

    const baseClient = createInMemoryMockClient(vm);
    const requestAiReviewSpy = vi.fn(
      async (sid: string, revId?: string | null) =>
        baseClient.requestAiReview!(sid, revId),
    );
    const dispatchSpy = vi.spyOn(baseClient, "dispatchCommand");
    const client: HapClient = {
      ...baseClient,
      requestAiReview: requestAiReviewSpy,
    };

    render(<App client={client} />);
    const reviewBtn = await screen.findByRole("button", {
      name: "別 AI にレビューさせる",
    });
    fireEvent.click(reviewBtn);

    const startBtn = await screen.findByRole("button", {
      name: "このモデルでレビュー開始",
    });
    fireEvent.click(startBtn);

    await waitFor(() => {
      expect(requestAiReviewSpy).toHaveBeenCalledTimes(1);
      expect(requestAiReviewSpy).toHaveBeenCalledWith("default", "rev-profile");
    });
    expect(dispatchSpy).not.toHaveBeenCalled();
  });

  it("DesignBrief 単独更新提案カードは前後差分を表示しレビューボタンを出さない", () => {
    const briefPending: PendingAiDiffViewModel = {
      run_id: "run-brief",
      base_revision: 3,
      idempotency_key: "idem-brief",
      rationale: "ヒアリング結果に基づく方針案",
      operations: [
        {
          op: "update_design_brief",
          brief: {
            priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES].reverse(),
            must_haves: ["パントリー"],
            avoid_list: ["北向きLDK"],
            tradeoff_summary: "将来1F完結を重視",
          },
        },
      ],
    };

    render(
      <AiDiffPreviewCard
        pending={briefPending}
        currentDesignBrief={{
          priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES],
          must_haves: [],
          avoid_list: [],
          tradeoff_summary: "",
        }}
        canRequestReview={true}
        onApprove={vi.fn()}
        onReject={vi.fn()}
        onRequestReview={vi.fn()}
      />,
    );

    expect(screen.getByText(/設計方針の更新提案/)).toBeInTheDocument();
    expect(screen.getAllByText(/パントリー/).length).toBeGreaterThanOrEqual(1);
    // 7軸すべて表示される（4〜7位入替も識別可能）
    expect(screen.getAllByText(/7\./).length).toBe(2);
    expect(
      screen.queryByRole("button", { name: "別 AI にレビューさせる" }),
    ).not.toBeInTheDocument();
  });

  it("DesignBrief 単独更新提案カードは reviewBusy 中ボタンを無効化する", () => {
    const briefPending: PendingAiDiffViewModel = {
      run_id: "run-brief-busy",
      base_revision: 1,
      idempotency_key: "idem-brief-busy",
      rationale: "方針案",
      operations: [
        {
          op: "update_design_brief",
          brief: {
            priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES],
            must_haves: ["新タグ"],
            avoid_list: [],
            tradeoff_summary: "新要約",
          },
        },
      ],
    };
    render(
      <AiDiffPreviewCard
        pending={briefPending}
        currentDesignBrief={{
          priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES],
          must_haves: ["旧タグ"],
          avoid_list: [],
          tradeoff_summary: "旧要約",
        }}
        reviewBusy={true}
        onApprove={vi.fn()}
        onReject={vi.fn()}
      />,
    );
    expect(screen.getByText("変更前: 旧タグ")).toBeInTheDocument();
    expect(screen.getByText(/\+新タグ/)).toBeInTheDocument();
    expect(screen.getByText(/-旧タグ/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "承認して適用" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "却下" })).toBeDisabled();
  });

  it("AiSettingsModal でレビューAI設定（プロファイル・自動ON/OFF・最大ラウンド数）を保存できる", async () => {
    const onUpdateSettings = vi.fn<(s: AiSettings) => Promise<void>>(
      async () => {},
    );
    const settings: AiSettings = {
      active_profile_id: "p1",
      profiles: [
        {
          id: "p1",
          kind: "open_ai",
          display_name: "Designer",
          model_name: "gpt-4.1",
          endpoint_url: "https://api.openai.com/v1",
          cli_command: null,
          cli_args: [],
          secret_ref: null,
          timeout_secs: 180,
        },
        {
          id: "p2",
          kind: "anthropic",
          display_name: "Reviewer",
          model_name: "claude-sonnet-4-5",
          endpoint_url: "https://api.anthropic.com/v1",
          cli_command: null,
          cli_args: [],
          secret_ref: null,
          timeout_secs: 180,
        },
      ],
      registered_secret_keys: [],
      max_retries: 2,
      reviewer_enabled: false,
      reviewer_profile_id: null,
      reviewer_max_rounds: 1,
    };

    render(
      <AiSettingsModal
        open={true}
        aiSettings={settings}
        configuredSecretKeys={[]}
        onClose={vi.fn()}
        onUpdateSettings={onUpdateSettings}
        onStoreApiKey={vi.fn(async () => {})}
        onDeleteApiKey={vi.fn(async () => {})}
      />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "自動レビュー・詳細" }));
    fireEvent.click(screen.getByLabelText("自動壁打ちレビューを有効化"));
    fireEvent.change(screen.getByLabelText("レビュー用プロファイル"), {
      target: { value: "p2" },
    });
    fireEvent.change(screen.getByLabelText("最大ラウンド数"), {
      target: { value: "2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "レビュー設定を保存" }));

    await waitFor(() => {
      expect(onUpdateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          reviewer_profile_id: "p2",
          reviewer_enabled: true,
          reviewer_max_rounds: 2,
        }),
      );
    });

    // 自動レビューを OFF にするとモデル選択プルダウンは非表示になる
    fireEvent.click(screen.getByLabelText("自動壁打ちレビューを有効化"));
    expect(
      screen.queryByLabelText("レビュー用プロファイル"),
    ).not.toBeInTheDocument();
  });

  it("DesignBriefPanel は外部からの tradeoff_summary 更新でドラフトをリセットする", () => {
    const vm1 = createDefaultMockViewModel("Brief Reset");
    vm1.design_brief = {
      priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES],
      must_haves: [],
      avoid_list: [],
      tradeoff_summary: "初期要約",
    };
    const { rerender } = render(
      <DesignBriefPanel viewModel={vm1} onApplyHumanPatch={vi.fn()} />,
    );
    const ta = screen.getByLabelText("競合時の判断基準要約") as HTMLTextAreaElement;
    fireEvent.change(ta, { target: { value: "未反映のドラフト" } });
    expect(ta.value).toBe("未反映のドラフト");

    const vm2 = createDefaultMockViewModel("Brief Reset");
    vm2.design_brief = {
      ...vm1.design_brief,
      tradeoff_summary: "外部更新された要約",
    };
    rerender(<DesignBriefPanel viewModel={vm2} onApplyHumanPatch={vi.fn()} />);
    expect(ta.value).toBe("外部更新された要約");
  });
});
