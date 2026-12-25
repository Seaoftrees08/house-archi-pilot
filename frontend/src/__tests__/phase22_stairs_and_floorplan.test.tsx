import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { AiSettings, PendingAiDiffViewModel } from "../api/types";
import { AiSettingsModal } from "../panels/AiSettingsModal";
import { useUiStore } from "../store/uiStore";

describe("Phase 22 Slice A: 複数モデル登録・レビュー選択ダイアログ・階切替・差分要約・選択連携", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    useUiStore.setState({
      activeTool: "select",
      activeMainTab: "floorplan",
      rightSidebarTab: "ai_chat",
      bottomPanelTab: "diagnostics",
      settingsOpen: false,
      diffPreviewMode: "after",
      aiActivitiesBySession: {},
    });
  });

  it("T-AIUI-04: 1 APIキー複数モデル登録・個別削除時の共有キー保護・キー削除時の参照モデル警告・自動レビュー条件展開", async () => {
    const user = userEvent.setup();
    const deleteKeySpy = vi.fn(async () => {});
    const updateSpy = vi.fn(async () => {});
    const initial: AiSettings = {
      active_profile_id: "gemini:gemini-4-helium",
      profiles: [
        {
          id: "gemini:gemini-4-helium",
          kind: "gemini",
          display_name: "Gemini Helium",
          model_name: "gemini-4-helium",
          endpoint_url: "https://generativelanguage.googleapis.com",
          cli_command: null,
          cli_args: [],
          secret_ref: { key_id: "gemini_key" },
          timeout_secs: 180,
        },
        {
          id: "gemini:gemini-4-hydrogen",
          kind: "gemini",
          display_name: "Gemini Hydrogen",
          model_name: "gemini-4-hydrogen",
          endpoint_url: "https://generativelanguage.googleapis.com",
          cli_command: null,
          cli_args: [],
          secret_ref: { key_id: "gemini_key" },
          timeout_secs: 180,
        },
      ],
      registered_secret_keys: ["gemini_key"],
      max_retries: 2,
      reviewer_enabled: false,
      reviewer_profile_id: null,
      reviewer_max_rounds: 1,
    };

    const { rerender } = render(
      <AiSettingsModal
        open={true}
        aiSettings={initial}
        configuredSecretKeys={["gemini_key"]}
        onClose={vi.fn()}
        onUpdateSettings={updateSpy}
        onStoreApiKey={vi.fn(async () => {})}
        onDeleteApiKey={deleteKeySpy}
      />,
    );

    // 同じキーで 3 件目のモデルを追加（表示名未入力時は「プロバイダ名 / モデル名」が自動命名される）
    await user.selectOptions(screen.getByLabelText("プロバイダ種別"), "gemini");
    const customModel = screen.getByLabelText("モデル名（自由入力）");
    await user.clear(customModel);
    await user.type(customModel, "gemini-4-neon");
    await user.click(screen.getByRole("button", { name: "モデルを追加" }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          profiles: expect.arrayContaining([
            expect.objectContaining({
              id: "gemini:gemini-4-neon",
              display_name: "Google Gemini / gemini-4-neon",
              secret_ref: { key_id: "gemini_key" },
            }),
          ]),
        }),
      );
    });

    // 個別モデル削除時に共有 API キーは削除されない
    const deleteBtns = screen.getAllByRole("button", { name: "削除" });
    await user.click(deleteBtns[0]);
    expect(deleteKeySpy).not.toHaveBeenCalled();

    // タブ2: 自動レビュー OFF 時はプルダウン非表示、ON 時に展開
    await user.click(screen.getByRole("tab", { name: "自動レビュー・詳細" }));
    expect(
      screen.queryByLabelText("レビュー用プロファイル"),
    ).not.toBeInTheDocument();
    await user.click(screen.getByLabelText("自動壁打ちレビューを有効化"));
    expect(screen.getByLabelText("レビュー用プロファイル")).toBeInTheDocument();

    // 詳細設定のタイムアウト秒数が「詳細設定を保存」ボタンで保存される
    const timeoutInput = screen.getByLabelText(/タイムアウト秒数/);
    await user.clear(timeoutInput);
    await user.type(timeoutInput, "240");
    await user.click(screen.getByRole("button", { name: "詳細設定を保存" }));
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          profiles: expect.arrayContaining([
            expect.objectContaining({ timeout_secs: 240 }),
          ]),
        }),
      );
    });

    // API キー削除時は参照中モデル一覧が警告ダイアログに表示され、確認後にのみ削除される
    rerender(
      <AiSettingsModal
        open={true}
        aiSettings={initial}
        configuredSecretKeys={["gemini_key"]}
        onClose={vi.fn()}
        onUpdateSettings={updateSpy}
        onStoreApiKey={vi.fn(async () => {})}
        onDeleteApiKey={deleteKeySpy}
      />,
    );
    await user.click(screen.getByRole("button", { name: "削除" }));
    const alertDlg = await screen.findByRole("alertdialog");
    expect(alertDlg).toHaveTextContent("Gemini Helium");
    expect(alertDlg).toHaveTextContent("Gemini Hydrogen");
    expect(deleteKeySpy).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "削除を実行" }));
    await waitFor(() => expect(deleteKeySpy).toHaveBeenCalledWith("gemini_key"));
  });

  it("T-AIUI-05: reviewer_profile_id 未設定でもレビューボタンが有効で作成元モデルバッジ・別モデル選択ができる", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    vm.ai_settings = {
      active_profile_id: "gemini:helium",
      profiles: [
        {
          id: "gemini:helium",
          kind: "gemini",
          display_name: "Gemini Helium",
          model_name: "gemini-4-helium",
          endpoint_url: "https://generativelanguage.googleapis.com",
          cli_command: null,
          cli_args: [],
          secret_ref: { key_id: "gemini_key" },
          timeout_secs: 180,
        },
        {
          id: "gemini:neon",
          kind: "gemini",
          display_name: "Gemini Neon",
          model_name: "gemini-4-neon",
          endpoint_url: "https://generativelanguage.googleapis.com",
          cli_command: null,
          cli_args: [],
          secret_ref: { key_id: "gemini_key" },
          timeout_secs: 180,
        },
      ],
      registered_secret_keys: ["gemini_key"],
      max_retries: 2,
      reviewer_enabled: false,
      reviewer_profile_id: null,
      reviewer_max_rounds: 1,
    };
    const pending: PendingAiDiffViewModel = {
      run_id: "run-pick",
      base_revision: 0,
      idempotency_key: "idem-pick",
      rationale: "LDK変更案",
      designer_profile_id: "gemini:helium",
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

    const baseClient = createInMemoryMockClient(vm);
    const reviewSpy = vi.fn(async (sid: string, revId?: string | null) =>
      baseClient.requestAiReview!(sid, revId),
    );
    const client: HapClient = { ...baseClient, requestAiReview: reviewSpy };

    render(<App client={client} />);
    const reviewBtn = await screen.findByRole("button", {
      name: "別 AI にレビューさせる",
    });
    expect(reviewBtn).not.toBeDisabled();
    await user.click(reviewBtn);

    expect(
      await screen.findByText("どのモデルでレビューしますか？"),
    ).toBeInTheDocument();
    expect(screen.getByText("作成元モデル")).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "このモデルでレビュー開始" }),
    );
    await waitFor(() => {
      expect(reviewSpy).toHaveBeenCalledWith("default", "gemini:neon");
    });
  });

  it("階切替セグメントボタンとキーボード切替・DiffSummaryDto・前後切替・選択連携・却下理由チップ", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1Id = vm.floorplan.floors[0].id;
    const f2Id = "00000000-0000-4000-8000-000000000002";
    const roomId = "00000000-0000-4000-8000-000000000099";
    vm.floorplan.floors.push({
      ...vm.floorplan.floors[0],
      id: f2Id,
      floor_index: 2,
      name: "2F",
    });
    const ldkPoly = [
      { x: 0, y: 0 },
      { x: 5460, y: 0 },
      { x: 5460, y: 4550 },
      { x: 0, y: 4550 },
    ];
    vm.floorplan.floors[0].rooms = [
      {
        id: roomId,
        name: "LDK",
        kind: "living",
        polygon: ldkPoly,
        ceiling_height_override_mm: null,
        is_void: false,
        finish_ref_id: null,
        is_locked: false,
        notes: "",
      },
    ];
    vm.properties.selection = { kind: "room", id: roomId };
    vm.properties.selected_properties = {
      kind: "room",
      floor_id: f1Id,
      room: {
        id: roomId,
        name: "LDK",
        kind: "living",
        polygon: ldkPoly,
        ceiling_height_override: null,
        is_void: false,
        finish_ref_id: null,
        notes: "",
      },
      is_effectively_locked: false,
    };

    const pending: PendingAiDiffViewModel = {
      run_id: "run-diff-a",
      base_revision: 0,
      idempotency_key: "idem-diff-a",
      rationale: "LDKを拡張",
      operations: [
        {
          op: "remove_room",
          floor_id: f1Id,
          room_id: roomId,
        },
      ],
      summary: {
        room_area_changes: [
          {
            floor_name: "1F",
            room_name: "LDK",
            before_tatami: 15.0,
            after_tatami: 18.0,
            delta_tatami: 3.0,
          },
        ],
        total_tsubo_before: 30.0,
        total_tsubo_after: 31.5,
        score_before: 80,
        score_after: 86,
        resolved_diagnostics_count: 1,
        new_diagnostics_count: 0,
        must_have_checks: [
          {
            requirement: "パントリー",
            verified_by_rust: true,
            satisfied: true,
            evidence: "パントリーあり",
          },
          {
            requirement: "和室不要",
            verified_by_rust: false,
            satisfied: null,
            evidence: "否定表現を含むためAIレビュー判定対象",
          },
        ],
      },
    };
    vm.pending_ai_diff = pending;
    vm.ai_sessions[0].pending_ai_diff = pending;
    vm.ai_sessions[0].has_pending_diff = true;

    const baseClient = createInMemoryMockClient(vm);
    const dispatchSpy = vi.spyOn(baseClient, "dispatchCommand");
    render(<App client={baseClient} />);

    // 1. 階切替セグメントボタン（1クリック + キーボード Alt+2）
    const group = await screen.findByRole("group", { name: "階切替" });
    expect(group).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "2F" }));
    expect(dispatchSpy).toHaveBeenCalledWith({
      command: "set_active_floor",
      floor_id: f2Id,
    });
    fireEvent.keyDown(window, { key: "1", altKey: true });
    expect(dispatchSpy).toHaveBeenCalledWith({
      command: "set_active_floor",
      floor_id: f1Id,
    });

    // 2. DiffSummaryDto + must_haves 表示 + 変更前/後切替
    const summaryBox = screen.getByTestId("diff-summary-box");
    expect(summaryBox).toHaveTextContent("30.0坪");
    expect(summaryBox).toHaveTextContent("31.5坪");
    expect(summaryBox).toHaveTextContent("86点");
    expect(summaryBox).toHaveTextContent("LDK");
    expect(summaryBox).toHaveTextContent("Rust確証");
    expect(summaryBox).toHaveTextContent("AI未検証");

    // 単一階提案でもキャンバス上の「変更前 / 変更後」トグルバーが表示されること
    const canvasDiffBar = screen.getByLabelText("差分プレビュー階切替");
    expect(canvasDiffBar).toBeInTheDocument();
    const beforeBtns = screen.getAllByRole("button", { name: "変更前" });
    expect(beforeBtns.length).toBeGreaterThanOrEqual(2);
    fireEvent.click(beforeBtns[0]);
    await waitFor(() => {
      expect(useUiStore.getState().diffPreviewMode).toBe("before");
    });

    // 3. 選択中要素バッジ表示 & 解除
    expect(screen.getByTestId("ai-selection-badge")).toHaveTextContent("1F LDK");
    await user.click(screen.getByRole("button", { name: "選択要素コンテキストを解除" }));
    expect(screen.queryByTestId("ai-selection-badge")).not.toBeInTheDocument();

    // 4. 却下理由チップクリックで reason が送信される
    await user.click(screen.getByRole("button", { name: "動線が悪い" }));
    expect(dispatchSpy).toHaveBeenCalledWith({
      command: "reject_ai_proposal",
      run_id: "run-diff-a",
      reason: "動線が悪い",
    });
  });

  it("Slice B-1: 階段/開口7種描画・下階透かし・外周寸法線・StatusBar法規比率・吹抜ロック拒否", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    const f2Id = "00000000-0000-0000-0000-000000000f02";
    const stairId = "00000000-0000-0000-0000-000000000501";
    const stairFp = [
      { x: 0, y: 0 },
      { x: 1820, y: 0 },
      { x: 1820, y: 1820 },
      { x: 0, y: 1820 },
    ];
    f1.stairs = [
      {
        id: stairId,
        kind: "u_shaped",
        footprint: stairFp,
        width_mm: 910,
        step_count: 14,
        riser_height_mm: 207,
        tread_depth_mm: 210,
        from_floor: f1.id,
        to_floor: f2Id,
        entry_side: "south",
        exit_side: "south",
        turn_direction: "clockwise",
        corner_style: "winder2_per90",
        geometry: {
          resolved_entry_side: "south",
          resolved_exit_side: "south",
          tread_lines: [
            {
              segment: { start: { x: 0, y: 455 }, end: { x: 910, y: 455 } },
              is_above_cut: false,
              step_index: 1,
            },
          ],
          landing_polygons: [],
          walk_path: [
            { x: 455, y: 100 },
            { x: 455, y: 1500 },
            { x: 1365, y: 1500 },
            { x: 1365, y: 100 },
          ],
          lower_walk_path: [
            { x: 455, y: 100 },
            { x: 455, y: 800 },
          ],
          cut_line: { start: { x: 0, y: 700 }, end: { x: 910, y: 800 } },
          up_label_pos: { x: 455, y: 300 },
          dn_label_pos: { x: 1365, y: 300 },
          entry_opening_edge: { start: { x: 0, y: 0 }, end: { x: 910, y: 0 } },
          exit_opening_edge: { start: { x: 910, y: 0 }, end: { x: 1820, y: 0 } },
          upper_guardrail_edges: [],
          center_divider: { start: { x: 910, y: 0 }, end: { x: 910, y: 910 } },
          straight_run_mm: 1820,
          straight_tread_count: 9,
          min_winder_tread_at_300mm: 212,
        },
        is_locked: false,
      },
    ];
    f1.openings = [
      {
        id: "op-ent",
        wall_id: "w1",
        kind: "hinged_door",
        offset_from_start_mm: 0,
        width_mm: 900,
        height_mm: 2100,
        sill_height_mm: 0,
        swing_side: "left",
        swing_direction: "pull",
        start: { x: 0, y: 0 },
        end: { x: 900, y: 0 },
        wall_role: "exterior",
        wall_thickness_mm: 150,
        semantic_role: "entrance_door",
        exterior_normal_x1000: { x: 0, y: -1000 },
        is_locked: false,
      },
      {
        id: "op-sweep",
        wall_id: "w1",
        kind: "window",
        offset_from_start_mm: 1500,
        width_mm: 1650,
        height_mm: 2000,
        sill_height_mm: 0,
        swing_side: "left",
        swing_direction: "none",
        start: { x: 1500, y: 0 },
        end: { x: 3150, y: 0 },
        wall_role: "exterior",
        wall_thickness_mm: 150,
        semantic_role: "sweep_window",
        exterior_normal_x1000: { x: 0, y: -1000 },
        is_locked: false,
      },
    ];
    f1.outer_dimensions = [
      {
        start: { x: 0, y: 0 },
        end: { x: 9100, y: 0 },
        length_mm: 9100,
        side_name: "south",
        offset_mm: 700,
      },
    ];
    vm.floorplan.floors.push({
      id: f2Id,
      floor_index: 2,
      name: "2F",
      fl_elevation_mm: 3350,
      floor_height_mm: 2700,
      default_ceiling_height_mm: 2400,
      rooms: [
        {
          id: "void-locked",
          name: "階段吹抜",
          kind: "void",
          polygon: stairFp,
          ceiling_height_override_mm: null,
          is_void: true,
          finish_ref_id: null,
          notes: "",
          is_locked: true,
        },
      ],
      walls: [],
      columns: [],
      openings: [],
      stairs: [],
      incoming_stairs: [
        {
          id: stairId,
          from_floor_id: f1.id,
          from_floor_name: "1F",
          kind: "u_shaped",
          footprint: stairFp,
          step_count: 14,
          corner_style: "winder2_per90",
          turn_direction: "clockwise",
          geometry: f1.stairs[0].geometry!,
          is_locked: false,
        },
      ],
      outer_dimensions: [],
      is_locked: false,
    });
    vm.estimate.site_ratios = {
      building_coverage_percent: 65.0,
      building_coverage_limit_percent: 60.0,
      floor_area_ratio_percent: 120.0,
      floor_area_ratio_limit_percent: 200.0,
      floor_tsubo_breakdown: [
        { floor_name: "1F", tsubo: 18.0 },
        { floor_name: "2F", tsubo: 16.0 },
      ],
    };

    const { buildMoveStairWithVoidBatch } = await import("../canvas/patchBuilder");
    const lockedMove = buildMoveStairWithVoidBatch(
      f1.id,
      f1.stairs[0],
      { x: 910, y: 0 },
      vm.floorplan.floors,
    );
    expect(lockedMove.ok).toBe(false);
    if (!lockedMove.ok) {
      expect(lockedMove.reason).toContain("ロック");
    }

    const baseClient = createInMemoryMockClient(vm);
    render(<App client={baseClient} />);

    // StatusBar 法規比率表示 + 超過赤強調
    expect(await screen.findByTestId("status-floor-tsubo")).toHaveTextContent("1F:18.0坪");
    expect(screen.getByTestId("status-coverage-ratio")).toHaveClass("ratio-exceeded");
    expect(screen.getByTestId("status-far-ratio")).not.toHaveClass("ratio-exceeded");

    // 玄関ドア・掃き出し窓 role 描画 & UP 表示 & 外周寸法線
    const svg = screen.getByTestId("floorplan-svg");
    expect(svg.querySelector('[data-role="entrance_door"]')).not.toBeNull();
    expect(svg.querySelector('[data-role="sweep_window"]')).not.toBeNull();
    expect(svg.querySelector('[data-layer="outer-dimensions"]')).not.toBeNull();
    expect(svg.textContent).toContain("UP");
    expect(svg.textContent).toContain("9,100mm");

    // 2F 切替で incoming_stairs (DN) & 下階透かしトグル有効化
    await user.click(screen.getByRole("button", { name: "2F" }));
    await waitFor(() => {
      expect(screen.getByTestId("floorplan-svg").textContent).toContain("DN");
    });
    const underlayBtn = screen.getByRole("button", { name: "下階透かし" });
    expect(underlayBtn).not.toBeDisabled();
    await user.click(underlayBtn);
    await waitFor(() => {
      expect(
        screen.getByTestId("floorplan-svg").querySelector('[data-layer="underlay"]'),
      ).not.toBeNull();
    });
  });

  it("Slice B-2: 動線表示オーバーレイ・設計方針動線設定・診断平易説明とAI修正依頼", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    vm.floorplan.circulation = {
      edges: [
        {
          floor_id: f1.id,
          from: { x: 0, y: 0 },
          to: { x: 1820, y: 1820 },
          kind: "exterior_door",
        },
      ],
      blocked_points: [{ floor_id: f1.id, point: { x: 3640, y: 3640 } }],
      unreachable_room_ids: [],
      lifestyle_goal_results: [
        {
          goal_id: "return_handwash",
          template_id: "return_handwash",
          name: "帰宅ただいま手洗い",
          priority: "prefer",
          status: "passed",
          intermediate_rooms: 1,
          max_intermediate_rooms: 1,
          distance_mm: 2730,
          detail: "経由1室で接続されています",
        },
      ],
    };
    vm.diagnostics = {
      report: {
        diagnostics: [
          {
            rule_id: "LAW-002",
            severity: "warning",
            floor_id: f1.id,
            target_ids: ["r1"],
            location: { x: 910, y: 910 },
            message: "居室 'LDK' の窓面積が床面積の1/7目安を下回っています",
            expected: ">= 1/7",
            actual: "0.0m²",
          },
        ],
      },
      explanations: {
        "LAW-002": "採光確保のため床面積の1/7以上の窓面積が目安です（採光補正係数=1.0）。",
      },
    };
    vm.properties.circulation_preferences = {
      allow_separate_bath_and_washroom: false,
      strict_toilet_isolation: false,
      lifestyle_goals: [],
    };

    const baseClient = createInMemoryMockClient(vm);
    const submitSpy = vi.fn(async (prompt: string) =>
      baseClient.submitAiPrompt(prompt),
    );
    const client: HapClient = { ...baseClient, submitAiPrompt: submitSpy };
    render(<App client={client} />);

    // 動線表示トグル ON -> Layer 6.5 表示
    const circBtn = await screen.findByRole("button", { name: "動線表示" });
    await user.click(circBtn);
    await waitFor(() => {
      expect(
        screen.getByTestId("floorplan-svg").querySelector('[data-layer="circulation"]'),
      ).not.toBeNull();
    });

    // DiagnosticsPanel の平易説明 & 生活動線達成状況 & AI に修正依頼
    expect(screen.getByText(/なぜ問題か: 採光確保のため/)).toBeInTheDocument();
    expect(screen.getByTestId("lifestyle-goals-summary")).toHaveTextContent(
      "帰宅ただいま手洗い",
    );
    await user.click(screen.getByRole("button", { name: "AI に修正依頼" }));
    await waitFor(() => {
      expect(submitSpy).toHaveBeenCalledWith(
        expect.stringContaining("LAW-002"),
        expect.any(String),
      );
    });

    // DesignBriefPanel 動線方針タブ
    await user.click(screen.getByRole("tab", { name: "設計方針" }));
    expect(
      await screen.findByTestId("circulation-preferences-section"),
    ).toBeInTheDocument();
    await user.click(
      screen.getByRole("button", { name: "+ 帰宅ただいま手洗い" }),
    );
    await waitFor(() => {
      expect(
        screen.getByLabelText("帰宅ただいま手洗いの優先度"),
      ).toBeInTheDocument();
    });
  });

  it("Slice B-3: 設備シンボル・家具ガイド表示切替・自動配置設備のadd_fixture永続化", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    f1.fixtures = [
      {
        id: "fx-auto-kitchen",
        room_id: "r1",
        name: "システムキッチン",
        spec: {
          kind: "kitchen",
          layout: "i_style",
          aisle_width_mm: 950,
          has_cupboard: false,
        },
        origin: { x: 2600, y: 3500 },
        polygon: [
          { x: 50, y: 3500 },
          { x: 2600, y: 3500 },
          { x: 2600, y: 2850 },
          { x: 50, y: 2850 },
        ],
        facing: "south",
        width_mm: 2550,
        depth_mm: 650,
        height_mm: 850,
        elevation_mm: 0,
        preset_id: "kitchen_i_2550",
        is_auto_placed: true,
        is_locked: false,
      },
      {
        id: "fx-toilet-tanked",
        room_id: "r2",
        name: "トイレ",
        spec: {
          kind: "toilet",
          style: "tanked",
          has_handwash_counter: false,
        },
        origin: { x: 4000, y: 3500 },
        polygon: [
          { x: 3600, y: 3500 },
          { x: 4000, y: 3500 },
          { x: 4000, y: 2740 },
          { x: 3600, y: 2740 },
        ],
        facing: "south",
        width_mm: 400,
        depth_mm: 760,
        height_mm: 900,
        elevation_mm: 0,
        preset_id: "toilet_tanked",
        is_auto_placed: false,
        is_locked: false,
      },
    ];
    f1.furniture_guides = [
      {
        room_id: "r1",
        kind: "dining_set",
        polygon: [
          { x: 500, y: 500 },
          { x: 2000, y: 500 },
          { x: 2000, y: 1350 },
          { x: 500, y: 1350 },
        ],
        facing: "south",
        width_mm: 1500,
        depth_mm: 850,
        label: "ダイニング",
      },
    ];

    const baseClient = createInMemoryMockClient(vm);
    const dispatchSpy = vi.spyOn(baseClient, "dispatchCommand");
    render(<App client={baseClient} />);

    // Layer 3.5: 設備シンボルと家具ガイドが初期表示されている
    const svg = await screen.findByTestId("floorplan-svg");
    expect(svg.querySelector('[data-layer="fixtures"]')).not.toBeNull();
    expect(svg.querySelector('[data-fixture-kind="kitchen"]')).not.toBeNull();
    expect(svg.querySelector('[data-fixture-kind="toilet"]')).not.toBeNull();
    expect(svg.querySelector('[data-layer="furniture-guides"]')).not.toBeNull();

    // 表示トグル OFF で非表示になる
    await user.click(screen.getByRole("button", { name: "家具目安" }));
    await waitFor(() => {
      expect(
        screen.getByTestId("floorplan-svg").querySelector('[data-layer="furniture-guides"]'),
      ).toBeNull();
    });

    // 自動配置キッチンを選択してプリセット変更 -> add_fixture が発行される
    const kitchenEl = screen
      .getByTestId("floorplan-svg")
      .querySelector('[data-fixture-id="fx-auto-kitchen"]');
    expect(kitchenEl).not.toBeNull();
    await user.click(kitchenEl!);
    await user.click(screen.getByRole("tab", { name: "Properties" }));
    const presetSelect = await screen.findByLabelText("設備プリセット");
    await user.selectOptions(presetSelect, "kitchen_l_2550");

    await waitFor(() => {
      const calledAdd = dispatchSpy.mock.calls.some(([cmd]) => {
        if (cmd.command !== "apply_human_patch") return false;
        return cmd.batch.operations.some((op) => op.op === "add_fixture");
      });
      expect(calledAdd).toBe(true);
    });
  });
});
