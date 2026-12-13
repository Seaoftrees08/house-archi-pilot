import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import { useUiStore } from "../store/uiStore";

describe("Phase 18-D: Cline式BYOK UI・VS Code準拠マルチセッション・Model Picker", () => {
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
      aiProgressStepsBySession: {},
    });
  });

  it("T-18-05: AiSettingsModal でプロバイダ選択の自動補完・動的モデル取得・キーID手入力不要保存・公式 agy CLI 設定ができる", async () => {
    const user = userEvent.setup();
    const baseClient = createInMemoryMockClient();
    const fetchSpy = vi.fn(async (kind) =>
      kind === "antigravity"
        ? ["gemini-4-hydrogen-medium", "claude-sonnet-5-5-medium"]
        : ["gemini-2.5-pro", "custom-gemini-model"],
    );
    const storeSpy = vi.fn(baseClient.storeApiKey);
    const updateSpy = vi.fn(baseClient.updateAiSettings);

    const client: HapClient = {
      ...baseClient,
      fetchProviderModels: fetchSpy,
      storeApiKey: storeSpy,
      updateAiSettings: updateSpy,
    };

    render(<App client={client} />);
    await user.click(await screen.findByRole("button", { name: "BYOK設定" }));

    // 1. Google Gemini: APIキーID手入力なしで保存＋モデル一覧取得＋有効化
    const kindSelect = await screen.findByLabelText("プロバイダ種別");
    await user.selectOptions(kindSelect, "gemini");

    const endpointInput = screen.getByPlaceholderText(
      "https://generativelanguage.googleapis.com",
    ) as HTMLInputElement;
    expect(endpointInput.value).toBe(
      "https://generativelanguage.googleapis.com",
    );

    await user.click(screen.getByRole("button", { name: "一覧を取得" }));
    await waitFor(() => expect(fetchSpy).toHaveBeenCalled());

    const modelSelect = screen.getByLabelText(
      "推奨・取得モデル一覧",
    ) as HTMLSelectElement;
    await waitFor(() => {
      expect(
        Array.from(modelSelect.options).some(
          (o) => o.value === "custom-gemini-model",
        ),
      ).toBe(true);
    });
    await user.selectOptions(modelSelect, "custom-gemini-model");

    const dummyToken = ["dummy", "gem", "token", "xyz"].join("-");
    const apiKeyInput = screen.getByLabelText("APIキー値") as HTMLInputElement;
    await user.type(apiKeyInput, dummyToken);
    await user.click(screen.getByRole("button", { name: "保存して有効化" }));

    await waitFor(() => expect(storeSpy).toHaveBeenCalled());
    expect(storeSpy).toHaveBeenCalledWith("gemini_key", dummyToken);
    expect(apiKeyInput.value).toBe("");
    await waitFor(() => expect(updateSpy).toHaveBeenCalled());

    // 2. Antigravity: 公式 agy CLI モード（APIキー・URL不要）
    await user.selectOptions(kindSelect, "antigravity");
    expect(screen.queryByLabelText("APIキー値")).not.toBeInTheDocument();
    const cliInput = screen.getByLabelText(/CLIコマンド/) as HTMLInputElement;
    expect(cliInput.value).toBe("agy");

    await user.click(screen.getByRole("button", { name: "一覧を取得" }));
    await waitFor(() =>
      expect(fetchSpy).toHaveBeenCalledWith("antigravity", null, null, null),
    );
    await user.click(screen.getByRole("button", { name: "保存して有効化" }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenLastCalledWith(
        expect.objectContaining({
          active_profile_id: "antigravity-default",
          profiles: expect.arrayContaining([
            expect.objectContaining({
              id: "antigravity-default",
              kind: "antigravity",
              endpoint_url: null,
              cli_command: "agy",
              secret_ref: null,
            }),
          ]),
        }),
      );
    });
  });

  it("T-18-06: AiChatPanel で入力欄下部モデルピッカー切替・新規チャット・セッション一覧・バックグラウンド実行バッジを表示する", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    vm.ai_settings = {
      active_profile_id: "p-gemini",
      profiles: [
        {
          id: "p-gemini",
          kind: "gemini",
          display_name: "Google Gemini",
          model_name: "gemini-2.5-pro",
          endpoint_url: "https://generativelanguage.googleapis.com",
          cli_command: null,
          cli_args: [],
          secret_ref: { key_id: "gemini_key" },
          timeout_secs: 180,
        },
        {
          id: "p-ag",
          kind: "antigravity",
          display_name: "Antigravity",
          model_name: "gemini-4-hydrogen",
          endpoint_url: "http://localhost:8080/v1",
          cli_command: null,
          cli_args: [],
          secret_ref: null,
          timeout_secs: 180,
        },
      ],
      registered_secret_keys: ["gemini_key"],
      max_retries: 2,
    };
    vm.ai_sessions = [
      {
        session_id: "s-running",
        title: "2階建て間取り案",
        created_at: "2026-12-13T10:00:00Z",
        updated_at: "2026-12-13T10:01:00Z",
        profile_id: "p-gemini",
        thinking_effort: "medium",
        state_name: "generating_patch",
        message_count: 1,
        has_pending_diff: false,
        is_running: true,
        messages: [],
        pending_ai_diff: null,
        ai_state: { state: "generating_patch" },
        last_ai_trace: null,
      },
      {
        session_id: "s-idle",
        title: "相談チャット",
        created_at: "2026-12-13T10:02:00Z",
        updated_at: "2026-12-13T10:02:00Z",
        profile_id: "p-gemini",
        thinking_effort: "medium",
        state_name: "idle",
        message_count: 0,
        has_pending_diff: false,
        is_running: false,
        messages: [],
        pending_ai_diff: null,
        ai_state: { state: "idle" },
        last_ai_trace: null,
      },
    ];
    vm.active_session_id = "s-idle";

    const baseClient = createInMemoryMockClient(vm);
    const updateConfigSpy = vi.fn(baseClient.updateAiSessionConfig!);
    const createSpy = vi.fn(baseClient.createAiSession!);
    const switchSpy = vi.fn(baseClient.switchAiSession!);
    const client: HapClient = {
      ...baseClient,
      updateAiSessionConfig: updateConfigSpy,
      createAiSession: createSpy,
      switchAiSession: switchSpy,
    };

    render(<App client={client} />);

    // バックグラウンド実行中インジケータが表示されること
    expect(await screen.findByText(/他1件実行中/)).toBeInTheDocument();

    // 入力欄下部のモデルピッカーを開いてモデル検索・切替
    await user.click(screen.getByRole("button", { name: "モデルを選択" }));
    const searchInput = await screen.findByLabelText("モデルを検索");
    await user.type(searchInput, "hydrogen");
    await user.click(screen.getByRole("button", { name: /gemini-4-hydrogen/ }));

    await waitFor(() =>
      expect(updateConfigSpy).toHaveBeenCalledWith("s-idle", "p-ag", null),
    );
    expect(
      screen.getByRole("button", { name: "モデルを選択" }),
    ).toHaveTextContent("gemini-4-hydrogen");

    // + 新規チャットボタンでセッション作成
    await user.click(screen.getByRole("button", { name: "新しいチャット" }));
    await waitFor(() => expect(createSpy).toHaveBeenCalled());

    // セッション切替メニューで「2階建て間取り案 (思考中)」を選択
    await user.click(screen.getByRole("button", { name: "セッション切替" }));
    const list = await screen.findByLabelText("チャットセッション一覧");
    expect(list).toHaveTextContent("2階建て間取り案");
    expect(list).toHaveTextContent("思考中");

    await user.click(screen.getByRole("button", { name: /2階建て間取り案/ }));
    await waitFor(() =>
      expect(switchSpy).toHaveBeenCalledWith("s-running"),
    );
  });
});
