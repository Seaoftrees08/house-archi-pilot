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
});
