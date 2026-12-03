import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { ViewModel } from "../api/types";
import { useUiStore } from "../store/uiStore";

describe("Phase 12: VS Code風シェル UI・承認フロー・ロック表示・BYOK隔離", () => {
  beforeEach(() => {
    useUiStore.setState({
      activeTool: "select",
      activeMainTab: "floorplan",
      rightSidebarTab: "ai_chat",
      bottomPanelTab: "diagnostics",
      settingsOpen: false,
      gridSnapEnabled: true,
      highlightedTargetId: null,
      statusMessage: null,
    });
  });

  it("T-F01: pending_ai_diff があるときのみ承認/却下UIが表示され、承認で ApproveAiProposal が1回だけ呼ばれる", async () => {
    const user = userEvent.setup();
    const vmNoPending = createDefaultMockViewModel();
    const dispatchSpy = vi.fn(async () => ({
      events: [],
      view_model: createDefaultMockViewModel(),
    }));
    const clientNoPending: HapClient = {
      ...createInMemoryMockClient(vmNoPending),
      dispatchCommand: dispatchSpy,
    };

    const { unmount } = render(<App client={clientNoPending} />);
    await waitFor(() =>
      expect(screen.getByText(/Untitled Project/)).toBeInTheDocument(),
    );
    expect(
      screen.queryByTestId("ai-diff-preview-card"),
    ).not.toBeInTheDocument();
    unmount();

    const vmPending: ViewModel = {
      ...createDefaultMockViewModel(),
      ai_state: {
        state: "waiting_for_approval",
        run_id: "run-tf01",
        base_revision: 7,
        batch: {
          idempotency_key: "idem-tf01",
          source: "ai_proposal",
          description: "LDKに壁を追加",
          operations: [],
        },
        rationale: "LDKに間仕切壁を追加",
        report: { diagnostics: [] },
      },
      pending_ai_diff: {
        run_id: "run-tf01",
        base_revision: 7,
        idempotency_key: "idem-tf01",
        rationale: "LDKに間仕切壁を追加",
        operations: [],
      },
    };

    const approveSpy = vi.fn(async () => ({
      events: [],
      view_model: createDefaultMockViewModel(),
    }));
    const clientPending: HapClient = {
      ...createInMemoryMockClient(vmPending),
      dispatchCommand: approveSpy,
    };

    render(<App client={clientPending} />);
    const card = await screen.findByTestId("ai-diff-preview-card");
    expect(card).toHaveTextContent("LDKに間仕切壁を追加");

    await user.click(screen.getByRole("button", { name: "承認して適用" }));
    expect(approveSpy).toHaveBeenCalledTimes(1);
    expect(approveSpy).toHaveBeenCalledWith({
      command: "approve_ai_proposal",
      run_id: "run-tf01",
      idempotency_key: "idem-tf01",
      expected_base_revision: 7,
    });
  });

  it("T-F02: is_effectively_locked == true のとき入力が disabled となり、SetLock で解除コマンドが送出される", async () => {
    const user = userEvent.setup();
    const vmLocked: ViewModel = createDefaultMockViewModel();
    const roomId = "00000000-0000-4000-8000-000000000010";
    const floorId = vmLocked.floorplan.floors[0].id;
    vmLocked.properties.selection = { kind: "room", id: roomId };
    vmLocked.properties.selected_properties = {
      kind: "room",
      floor_id: floorId,
      is_effectively_locked: true,
      room: {
        id: roomId,
        name: "玄関",
        kind: "entrance",
        polygon: [
          { x: 0, y: 0 },
          { x: 2000, y: 0 },
          { x: 2000, y: 2000 },
          { x: 0, y: 2000 },
        ],
        ceiling_height_override: null,
        is_void: false,
        finish_ref_id: null,
        notes: "",
      },
    };

    const dispatchSpy = vi.fn(async () => ({
      events: [],
      view_model: vmLocked,
    }));
    const client: HapClient = {
      ...createInMemoryMockClient(vmLocked),
      dispatchCommand: dispatchSpy,
    };

    useUiStore.setState({ rightSidebarTab: "properties" });
    render(<App client={client} />);

    const nameInput = await screen.findByLabelText("室名");
    expect(nameInput).toBeDisabled();
    expect(
      screen.getByText(/この要素はロック中（AI変更禁止）です/),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /ロック解除/ }));
    expect(dispatchSpy).toHaveBeenCalledWith({
      command: "set_lock",
      target: { kind: "room", id: roomId },
      locked: false,
    });
  });

  it("T-F03: store_api_key 送信後に画面状態・入力欄・ViewModel に API キー平文が残らない", async () => {
    const user = userEvent.setup();
    const dummySecret = ["dummy", "ui", "secret", "999"].join("-");
    const baseClient = createInMemoryMockClient();
    const storeSpy = vi.fn(baseClient.storeApiKey);
    const client: HapClient = {
      ...baseClient,
      storeApiKey: storeSpy,
    };

    render(<App client={client} />);
    await waitFor(() =>
      expect(screen.getByText(/Untitled Project/)).toBeInTheDocument(),
    );

    await user.click(screen.getByRole("button", { name: "BYOK" }));
    const keyInput = await screen.findByLabelText("APIキー値");
    await user.type(keyInput, dummySecret);
    await user.click(screen.getByRole("button", { name: "キーを保存" }));

    await waitFor(() =>
      expect(storeSpy).toHaveBeenCalledWith("openai_key", dummySecret),
    );

    // 入力値は即座に空になり、ViewModel や DOM 上の登録一覧にも平文が残らない
    expect((keyInput as HTMLInputElement).value).toBe("");
    const vmAfter = await client.getViewModel();
    expect(JSON.stringify(vmAfter)).not.toContain(dummySecret);
    expect(document.body.textContent).not.toContain(dummySecret);
    expect(vmAfter.configured_secret_keys).toContain("openai_key");
  });
});
