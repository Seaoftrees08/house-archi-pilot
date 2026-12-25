import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AiSettingsModal } from "../panels/AiSettingsModal";
import { AiChatPanel } from "../panels/AiChatPanel";
import type { AiSettings, ViewModel } from "../api/types";

function makeBaseSettings(): AiSettings {
  return {
    active_profile_id: "gemini:gemini-2.5-pro",
    profiles: [
      {
        id: "gemini:gemini-2.5-pro",
        kind: "gemini",
        display_name: "Gemini 2.5 Pro",
        model_name: "gemini-2.5-pro",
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
}

function makeViewModel(citations: ViewModel["ai_chat_history"][number]["citations"]): ViewModel {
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
      revision: 1,
      module_grid: { kind: "shaku910" },
      construction_method: "wood_post_and_beam",
      site_locked: false,
      roof_locked: false,
      can_undo: false,
      can_redo: false,
      is_dirty: false,
      current_file_path: null,
      active_floor_id: "f1",
      selection: { kind: "none" },
      selected_properties: null,
    },
    diagnostics: { report: { diagnostics: [] } },
    estimate: { summary: null },
    pending_ai_diff: null,
    ai_state: { state: "idle" },
    ai_settings: makeBaseSettings(),
    configured_secret_keys: ["gemini_key"],
    last_ai_trace: null,
    ai_chat_history: [
      {
        id: "m-assistant-1",
        role: "assistant",
        text: "乾太くんの寸法を調べました。",
        citations,
        timestamp: "12:00",
      },
    ],
    active_session_id: "default",
    ai_sessions: [
      {
        session_id: "default",
        title: "既定セッション",
        created_at: "12:00",
        updated_at: "12:00",
        profile_id: "gemini:gemini-2.5-pro",
        thinking_effort: "medium",
        state_name: "idle",
        message_count: 1,
        has_pending_diff: false,
        is_running: false,
        messages: [
          {
            id: "m-assistant-1",
            role: "assistant",
            text: "乾太くんの寸法を調べました。",
            citations,
            timestamp: "12:00",
          },
        ],
        pending_ai_diff: null,
        ai_state: { state: "idle" },
        last_ai_trace: null,
      },
    ],
    vault_status: "os_master_key",
  };
}

describe("Slice D: Web 検索設定 & 引用 UI", () => {
  it("AiSettingsModal タブ2で既定OFFから有効化し Tavily キー保存の再描画後も状態を維持し secret_ref 付きで保存できる", async () => {
    const user = userEvent.setup();
    const onUpdateSettings = vi.fn(async () => {});
    const onStoreApiKey = vi.fn(async () => {});

    const { rerender } = render(
      <AiSettingsModal
        open={true}
        aiSettings={makeBaseSettings()}
        configuredSecretKeys={["gemini_key"]}
        onClose={vi.fn()}
        onUpdateSettings={onUpdateSettings}
        onStoreApiKey={onStoreApiKey}
        onDeleteApiKey={vi.fn(async () => {})}
      />,
    );

    await user.click(screen.getByRole("tab", { name: "自動レビュー・詳細" }));

    const optInCheckbox = screen.getByLabelText("Web 検索を許可する") as HTMLInputElement;
    expect(optInCheckbox.checked).toBe(false);
    expect(screen.queryByLabelText("BYOK 検索プロバイダ")).not.toBeInTheDocument();

    await user.click(optInCheckbox);
    expect(optInCheckbox.checked).toBe(true);

    await user.click(screen.getByLabelText("プロバイダ内蔵 Web 検索を有効化"));
    await user.selectOptions(screen.getByLabelText("BYOK 検索プロバイダ"), "tavily");
    await user.type(screen.getByLabelText("Tavily APIキー"), "tvly-abc-123");
    await user.click(screen.getByRole("button", { name: "Tavily 保存" }));
    expect(onStoreApiKey).toHaveBeenCalledWith("web_search_tavily_key", "tvly-abc-123");

    // 親 App.tsx の refreshViewModel() 相当: 保存値自体は同じまま新しいオブジェクト参照で再描画
    rerender(
      <AiSettingsModal
        open={true}
        aiSettings={{
          ...makeBaseSettings(),
          web_search: {
            enabled: false,
            enable_provider_native_search: false,
            search_provider: "none",
            tavily_secret_ref: null,
            brave_secret_ref: null,
            max_calls_per_turn: 3,
          },
        }}
        configuredSecretKeys={["gemini_key", "web_search_tavily_key"]}
        onClose={vi.fn()}
        onUpdateSettings={onUpdateSettings}
        onStoreApiKey={onStoreApiKey}
        onDeleteApiKey={vi.fn(async () => {})}
      />,
    );

    // 未保存のフォーム状態が巻き戻っていないことを確認
    expect((screen.getByLabelText("Web 検索を許可する") as HTMLInputElement).checked).toBe(true);
    expect((screen.getByLabelText("BYOK 検索プロバイダ") as HTMLSelectElement).value).toBe("tavily");

    await user.click(screen.getByRole("button", { name: "Web 検索設定を保存" }));
    expect(onUpdateSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        web_search: expect.objectContaining({
          enabled: true,
          enable_provider_native_search: true,
          search_provider: "tavily",
          tavily_secret_ref: { key_id: "web_search_tavily_key" },
          max_calls_per_turn: 3,
        }),
      }),
    );
  });

  it("AiChatPanel は HTTPS の引用のみリンク化し非 HTTPS はリンク化しない", () => {
    const vm = makeViewModel([
      {
        title: "リンナイ公式",
        url: "https://example.com/rinnai",
        snippet: "幅 650mm",
      },
      {
        title: "危険リンク",
        url: "javascript:alert(1)",
      },
      {
        title: "HTTPリンク",
        url: "http://example.com/plain",
      },
    ]);

    render(
      <AiChatPanel
        viewModel={vm}
        aiBusy={false}
        proposalBusy={false}
        aiError={null}
        onSubmitPrompt={vi.fn()}
        onCancelPrompt={vi.fn()}
        onApproveProposal={vi.fn()}
        onRejectProposal={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const safeLink = screen.getByRole("link", { name: "リンナイ公式" });
    expect(safeLink).toHaveAttribute("href", "https://example.com/rinnai");
    expect(safeLink).toHaveAttribute("target", "_blank");
    expect(safeLink).toHaveAttribute("rel", "noopener noreferrer");

    expect(screen.queryByRole("link", { name: "危険リンク" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "HTTPリンク" })).not.toBeInTheDocument();
    expect(screen.getByText("危険リンク")).toBeInTheDocument();
    expect(screen.getByText("HTTPリンク")).toBeInTheDocument();
  });
});
