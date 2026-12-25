import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AiSessionSummaryDto,
  AiSettings,
  AiSettingsViewDto,
  DomainEvent,
  ModuleGrid,
  ProviderKind,
  SecretRef,
  TauriDispatchResponse,
  ThinkingEffort,
  UiCommand,
  VaultStatusMode,
  ViewModel,
} from "./types";

export interface HapClient {
  getViewModel(): Promise<ViewModel>;
  dispatchCommand(command: UiCommand): Promise<TauriDispatchResponse>;
  submitAiPrompt(
    prompt: string,
    thinkingEffort?: ThinkingEffort,
    sessionId?: string | null,
    profileId?: string | null,
    includeSelection?: boolean,
  ): Promise<TauriDispatchResponse>;
  requestAiReview?(
    sessionId: string,
    reviewerProfileId?: string | null,
  ): Promise<TauriDispatchResponse>;
  cancelAiPrompt(sessionId?: string | null): Promise<boolean>;
  createAiSession?(
    title?: string | null,
    profileId?: string | null,
  ): Promise<TauriDispatchResponse>;
  switchAiSession?(sessionId: string): Promise<TauriDispatchResponse>;
  deleteAiSession?(sessionId: string): Promise<TauriDispatchResponse>;
  updateAiSessionConfig?(
    sessionId: string,
    profileId?: string | null,
    thinkingEffort?: ThinkingEffort | null,
  ): Promise<TauriDispatchResponse>;
  getAiSettings(): Promise<AiSettingsViewDto>;
  updateAiSettings(settings: AiSettings): Promise<AiSettingsViewDto>;
  storeApiKey(keyId: string, apiKey: string): Promise<SecretRef>;
  deleteApiKey(keyId: string): Promise<void>;
  fetchProviderModels?(
    kind: ProviderKind,
    endpointUrl?: string | null,
    profileId?: string | null,
    apiKey?: string | null,
  ): Promise<string[]>;
  setVaultPassphrase?(passphrase: string | null): Promise<AiSettingsViewDto>;
  unlockSecretVault?(passphrase: string): Promise<AiSettingsViewDto>;
  pickOpenFile(): Promise<string | null>;
  pickSaveFile(defaultName?: string | null): Promise<string | null>;
  pickDiagnosticExportFile?(defaultName?: string | null): Promise<string | null>;
  exportDiagnosticReport?(path: string): Promise<string>;
  getDiagnosticReportJson?(): Promise<string>;
  listenDomainEvents(handler: (ev: DomainEvent) => void): Promise<() => void>;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

export function createTauriClient(): HapClient {
  return {
    getViewModel: () => invoke<ViewModel>("get_view_model"),
    dispatchCommand: (command) =>
      invoke<TauriDispatchResponse>("dispatch_command", { command }),
    submitAiPrompt: (
      prompt,
      thinkingEffort,
      sessionId = null,
      profileId = null,
      includeSelection = true,
    ) =>
      invoke<TauriDispatchResponse>("submit_ai_prompt", {
        session_id: sessionId,
        prompt,
        profile_id: profileId,
        thinking_effort: thinkingEffort ?? "medium",
        include_selection: includeSelection,
      }),
    requestAiReview: (sessionId, reviewerProfileId = null) =>
      invoke<TauriDispatchResponse>("request_ai_review", {
        session_id: sessionId,
        reviewer_profile_id: reviewerProfileId,
      }),
    cancelAiPrompt: (sessionId = null) =>
      invoke<boolean>("cancel_ai_prompt", { session_id: sessionId }),
    createAiSession: (title = null, profileId = null) =>
      invoke<TauriDispatchResponse>("create_ai_session", {
        title,
        profile_id: profileId,
      }),
    switchAiSession: (sessionId) =>
      invoke<TauriDispatchResponse>("switch_ai_session", {
        session_id: sessionId,
      }),
    deleteAiSession: (sessionId) =>
      invoke<TauriDispatchResponse>("delete_ai_session", {
        session_id: sessionId,
      }),
    updateAiSessionConfig: (sessionId, profileId = null, thinkingEffort = null) =>
      invoke<TauriDispatchResponse>("update_ai_session_config", {
        session_id: sessionId,
        profile_id: profileId,
        thinking_effort: thinkingEffort,
      }),
    getAiSettings: () => invoke<AiSettingsViewDto>("get_ai_settings"),
    updateAiSettings: (settings) =>
      invoke<AiSettingsViewDto>("update_ai_settings", { settings }),
    storeApiKey: (keyId, apiKey) =>
      invoke<SecretRef>("store_api_key", { key_id: keyId, api_key: apiKey }),
    deleteApiKey: (keyId) =>
      invoke<void>("delete_api_key", { key_id: keyId }),
    fetchProviderModels: (kind, endpointUrl = null, profileId = null, apiKey = null) =>
      invoke<string[]>("fetch_provider_models", {
        kind,
        endpoint_url: endpointUrl,
        profile_id: profileId,
        api_key: apiKey,
      }),
    setVaultPassphrase: (passphrase) =>
      invoke<AiSettingsViewDto>("set_vault_passphrase", { passphrase }),
    unlockSecretVault: (passphrase) =>
      invoke<AiSettingsViewDto>("unlock_secret_vault", { passphrase }),
    pickOpenFile: () => invoke<string | null>("pick_open_file"),
    pickSaveFile: (defaultName = null) =>
      invoke<string | null>("pick_save_file", { default_name: defaultName }),
    pickDiagnosticExportFile: (defaultName = null) =>
      invoke<string | null>("pick_diagnostic_export_file", {
        default_name: defaultName,
      }),
    exportDiagnosticReport: (path) =>
      invoke<string>("export_diagnostic_report", { path }),
    getDiagnosticReportJson: () =>
      invoke<string>("get_diagnostic_report_json"),
    listenDomainEvents: async (handler) => {
      const unlisten = await listen<DomainEvent>("hap://domain-event", (event) => {
        handler(event.payload);
      });
      return unlisten;
    },
  };
}

function makeDefaultSession(now = new Date().toISOString()): AiSessionSummaryDto {
  return {
    session_id: "default",
    title: "新しいチャット",
    created_at: now,
    updated_at: now,
    profile_id: null,
    thinking_effort: "medium",
    state_name: "idle",
    message_count: 0,
    has_pending_diff: false,
    is_running: false,
    messages: [],
    pending_ai_diff: null,
    ai_state: { state: "idle" },
    last_ai_trace: null,
  };
}

export function createDefaultMockViewModel(
  name = "Untitled Project",
  grid: ModuleGrid = { kind: "shaku910" },
): ViewModel {
  const floor1Id = "00000000-0000-4000-8000-000000000001";
  const defaultSession = makeDefaultSession();
  return {
    floorplan: {
      floors: [
        {
          id: floor1Id,
          floor_index: 1,
          name: "1F",
          fl_elevation_mm: 450,
          floor_height_mm: 2900,
          default_ceiling_height_mm: 2400,
          rooms: [],
          walls: [],
          columns: [],
          openings: [],
          stairs: [],
          is_locked: false,
        },
      ],
      site: {
        boundary: [
          { x: 0, y: 0 },
          { x: 15000, y: 0 },
          { x: 15000, y: 15000 },
          { x: 0, y: 15000 },
        ],
        north_azimuth_deg: 0,
        road_edges: [{ edge_index: 0, width: 6000, setback_required: false }],
        regulations: {
          building_coverage_limit_percent: 60,
          floor_area_ratio_limit_percent: 200,
          max_height: 10000,
          north_slant: null,
        },
        is_locked: false,
      },
      roof: {
        kind: "gable",
        pitch_ratio_tenths: 35,
        eaves_overhang_mm: 600,
        ridge_elevation_mm: 7200,
        material_ref_id: null,
        is_locked: false,
      },
      building_footprint_offset: { x: 0, y: 0 },
    },
    properties: {
      project_name: name,
      revision: 0,
      module_grid: grid,
      construction_method: "wood_post_and_beam",
      site_locked: false,
      roof_locked: false,
      can_undo: false,
      can_redo: false,
      is_dirty: false,
      current_file_path: null,
      active_floor_id: floor1Id,
      selection: { kind: "none" },
      selected_properties: null,
    },
    diagnostics: { report: { diagnostics: [] } },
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
    ai_sessions: [defaultSession],
    vault_status: "os_master_key",
    design_brief: null,
    quality_score: null,
  };
}

const MOCK_RECOMMENDED_MODELS: Record<ProviderKind, string[]> = {
  open_ai: ["gpt-5", "gpt-4.1", "o4-mini", "gpt-4o-mini"],
  anthropic: ["claude-sonnet-4-5", "claude-opus-4-5", "claude-haiku-4-5"],
  gemini: ["gemini-2.5-pro", "gemini-2.5-flash", "gemini-4-hydrogen"],
  open_router: ["openai/gpt-5", "anthropic/claude-sonnet-4.5", "google/gemini-2.5-pro"],
  antigravity: [
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-high",
    "gemini-4-neon-medium",
    "claude-sonnet-5-5-medium",
  ],
  open_code: ["gpt-5", "claude-sonnet-4-5", "gemini-2.5-pro"],
  local_llm: ["qwen2.5-coder:14b", "llama3.3:70b", "gemma3:12b"],
  cli: ["claude-sonnet-4-5", "gpt-5", "gemini-2.5-pro"],
};

/** ブラウザ単体プレビューおよびテスト用の最小インメモリクライアント。 */
export function createInMemoryMockClient(initial?: ViewModel): HapClient {
  let vm: ViewModel = initial
    ? structuredClone(initial)
    : createDefaultMockViewModel();
  if (!vm.ai_sessions || vm.ai_sessions.length === 0) {
    vm.ai_sessions = [makeDefaultSession()];
    vm.active_session_id = vm.ai_sessions[0].session_id;
  }
  if (
    vm.ai_sessions.length === 1 &&
    vm.ai_sessions[0].messages.length === 0 &&
    vm.ai_chat_history.length > 0
  ) {
    vm.ai_sessions[0].messages = structuredClone(vm.ai_chat_history);
    vm.ai_sessions[0].message_count = vm.ai_chat_history.length;
  }
  const secretKeys = new Set<string>(vm.configured_secret_keys);
  const listeners = new Set<(ev: DomainEvent) => void>();
  let vaultPassphrase: string | null = null;

  const syncTopLevelFromActive = () => {
    const active =
      vm.ai_sessions.find((s) => s.session_id === vm.active_session_id) ??
      vm.ai_sessions[0];
    if (!active) return;
    vm.active_session_id = active.session_id;
    vm.ai_chat_history = structuredClone(active.messages);
    vm.pending_ai_diff = structuredClone(active.pending_ai_diff);
    vm.ai_state = structuredClone(active.ai_state);
    vm.last_ai_trace = structuredClone(active.last_ai_trace);
  };

  const emit = (ev: DomainEvent) => {
    for (const listener of listeners) {
      listener(ev);
    }
  };

  return {
    async getViewModel() {
      return structuredClone(vm);
    },
    async dispatchCommand(command) {
      const events: DomainEvent[] = [];
      switch (command.command) {
        case "new_project": {
          vm = createDefaultMockViewModel(command.name, command.grid);
          events.push({ event: "document_updated", revision: 0 });
          break;
        }
        case "select_element": {
          vm.properties.selection = command.target;
          if (command.target.kind === "fixture") {
            const targetId = command.target.id;
            let matched: typeof vm.properties.selected_properties = null;
            for (const f of vm.floorplan.floors) {
              const fx = (f.fixtures ?? []).find((x) => x.id === targetId);
              if (fx) {
                matched = {
                  kind: "fixture",
                  floor_id: f.id,
                  fixture: structuredClone(fx),
                  is_effectively_locked: fx.is_locked,
                };
                break;
              }
            }
            vm.properties.selected_properties = matched;
          }
          events.push({ event: "selection_changed", target: command.target });
          break;
        }
        case "set_active_floor": {
          vm.properties.active_floor_id = command.floor_id;
          events.push({
            event: "document_updated",
            revision: vm.properties.revision,
          });
          break;
        }
        case "save_project": {
          vm.properties.is_dirty = false;
          vm.properties.current_file_path = command.path;
          events.push({ event: "saved", path: command.path });
          break;
        }
        case "update_ai_settings": {
          vm.ai_settings = structuredClone(command.settings);
          events.push({ event: "ai_settings_updated" });
          break;
        }
        case "apply_human_patch": {
          for (const op of command.batch.operations) {
            if (op.op === "update_design_brief") {
              vm.design_brief = op.brief ? structuredClone(op.brief) : null;
            } else if (op.op === "update_circulation_preferences") {
              vm.properties.circulation_preferences = structuredClone(
                op.preferences,
              );
            } else if (op.op === "add_fixture" || op.op === "update_fixture") {
              const floor = vm.floorplan.floors.find((f) => f.id === op.floor_id);
              if (floor) {
                const list = floor.fixtures ?? [];
                const fx = op.fixture;
                const dto = {
                  id: fx.id,
                  room_id: fx.room_id ?? null,
                  name: fx.name,
                  spec: structuredClone(fx.spec),
                  origin: { ...fx.origin },
                  polygon: [
                    { x: fx.origin.x, y: fx.origin.y },
                    { x: fx.origin.x + fx.width, y: fx.origin.y },
                    { x: fx.origin.x + fx.width, y: fx.origin.y + fx.depth },
                    { x: fx.origin.x, y: fx.origin.y + fx.depth },
                  ],
                  facing: fx.facing,
                  width_mm: fx.width,
                  depth_mm: fx.depth,
                  height_mm: fx.height,
                  elevation_mm: fx.elevation ?? 0,
                  preset_id: fx.preset_id ?? null,
                  is_auto_placed: false,
                  is_locked: false,
                };
                const idx = list.findIndex((x) => x.id === fx.id);
                floor.fixtures =
                  idx >= 0
                    ? list.map((x, i) => (i === idx ? dto : x))
                    : [...list, dto];
              }
            } else if (op.op === "remove_fixture") {
              const floor = vm.floorplan.floors.find((f) => f.id === op.floor_id);
              if (floor) {
                floor.fixtures = (floor.fixtures ?? []).filter(
                  (x) => x.id !== op.fixture_id,
                );
              }
            }
          }
          vm.properties.revision += 1;
          vm.properties.is_dirty = true;
          events.push({
            event: "document_updated",
            revision: vm.properties.revision,
          });
          break;
        }
        case "trigger_heavy_calculation": {
          events.push({ event: "heavy_calculation_queued", kind: command.kind });
          break;
        }
        default: {
          vm.properties.revision += 1;
          vm.properties.is_dirty = true;
          events.push({
            event: "document_updated",
            revision: vm.properties.revision,
          });
        }
      }
      for (const ev of events) emit(ev);
      return { events, view_model: structuredClone(vm) };
    },
    async createAiSession(title = null, profileId = null) {
      const now = new Date().toISOString();
      const sessionId = `session-${crypto.randomUUID()}`;
      const next: AiSessionSummaryDto = {
        ...makeDefaultSession(now),
        session_id: sessionId,
        title: title?.trim() || `チャット ${vm.ai_sessions.length + 1}`,
        profile_id: profileId ?? vm.ai_settings.active_profile_id,
      };
      vm.ai_sessions.push(next);
      vm.active_session_id = sessionId;
      syncTopLevelFromActive();
      const ev: DomainEvent = { event: "ai_sessions_updated" };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async switchAiSession(sessionId) {
      const found = vm.ai_sessions.find((s) => s.session_id === sessionId);
      if (!found) {
        throw new Error(`session not found: ${sessionId}`);
      }
      vm.active_session_id = sessionId;
      syncTopLevelFromActive();
      const ev: DomainEvent = { event: "ai_sessions_updated" };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async deleteAiSession(sessionId) {
      const target = vm.ai_sessions.find((s) => s.session_id === sessionId);
      if (target?.is_running) {
        throw new Error("ai request is already running");
      }
      vm.ai_sessions = vm.ai_sessions.filter((s) => s.session_id !== sessionId);
      if (vm.ai_sessions.length === 0) {
        vm.ai_sessions.push(makeDefaultSession());
      }
      if (vm.active_session_id === sessionId) {
        vm.active_session_id = vm.ai_sessions[0].session_id;
      }
      syncTopLevelFromActive();
      const ev: DomainEvent = { event: "ai_sessions_updated" };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async updateAiSessionConfig(sessionId, profileId = null, thinkingEffort = null) {
      const target = vm.ai_sessions.find((s) => s.session_id === sessionId);
      if (!target) {
        throw new Error(`session not found: ${sessionId}`);
      }
      if (profileId) {
        target.profile_id = profileId;
      }
      if (thinkingEffort) {
        target.thinking_effort = thinkingEffort;
      }
      const ev: DomainEvent = { event: "ai_sessions_updated" };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async submitAiPrompt(prompt, thinkingEffort = "medium", sessionId = null, profileId = null) {
      const sid = sessionId ?? vm.active_session_id;
      let target = vm.ai_sessions.find((s) => s.session_id === sid);
      if (!target) {
        target = vm.ai_sessions[0];
      }
      if (profileId) {
        target.profile_id = profileId;
      }
      target.thinking_effort = thinkingEffort;
      if (target.messages.length === 0 && (target.title === "新しいチャット" || target.title.startsWith("チャット "))) {
        target.title = prompt.slice(0, 24);
      }
      target.messages.push({
        id: crypto.randomUUID(),
        role: "user",
        text: prompt,
        timestamp: new Date().toISOString(),
      });
      target.ai_state = {
        state: "escalated",
        run_id: "mock-run",
        reason: "モッククライアントでは実LLM通信を行いません",
        diagnostics: [],
      };
      target.state_name = "escalated";
      target.messages.push({
        id: crypto.randomUUID(),
        role: "assistant",
        text: "モッククライアントでは実LLM通信を行いません",
        run_id: "mock-run",
        outcome: "escalated",
        timestamp: new Date().toISOString(),
      });
      target.message_count = target.messages.length;
      if (target.session_id === vm.active_session_id) {
        syncTopLevelFromActive();
      }
      const ev: DomainEvent = {
        event: "ai_state_changed",
        session_id: target.session_id,
        state_name: "escalated",
      };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async requestAiReview(sessionId, reviewerProfileId = null) {
      const target = vm.ai_sessions.find((s) => s.session_id === sessionId);
      if (!target || !target.pending_ai_diff) {
        throw new Error("承認待ちの提案がないためレビューを開始できません");
      }
      const effectiveRevId =
        reviewerProfileId ?? vm.ai_settings.reviewer_profile_id;
      if (!effectiveRevId) {
        throw new Error("レビュー AI プロファイルが設定されていません");
      }
      if (
        reviewerProfileId &&
        !vm.ai_settings.profiles.some((p) => p.id === reviewerProfileId)
      ) {
        throw new Error(
          `指定されたレビュー AI プロファイル '${reviewerProfileId}' が見つかりません`,
        );
      }
      target.messages.push({
        id: crypto.randomUUID(),
        role: "assistant",
        text: "モッククライアントでは実レビューLLM通信を行いません（元の提案を維持）。",
        run_id: target.pending_ai_diff.run_id,
        outcome: "review_kept",
        timestamp: new Date().toISOString(),
      });
      target.message_count = target.messages.length;
      if (target.session_id === vm.active_session_id) {
        syncTopLevelFromActive();
      }
      const ev: DomainEvent = {
        event: "ai_state_changed",
        session_id: target.session_id,
        state_name: target.state_name,
      };
      emit(ev);
      return { events: [ev], view_model: structuredClone(vm) };
    },
    async cancelAiPrompt() {
      return false;
    },
    async getAiSettings() {
      return {
        settings: structuredClone(vm.ai_settings),
        configured_secret_keys: Array.from(secretKeys),
        vault_status: vm.vault_status,
      };
    },
    async updateAiSettings(settings) {
      vm.ai_settings = structuredClone(settings);
      emit({ event: "ai_settings_updated" });
      return {
        settings: structuredClone(vm.ai_settings),
        configured_secret_keys: Array.from(secretKeys),
        vault_status: vm.vault_status,
      };
    },
    async storeApiKey(keyId) {
      if (vm.vault_status === "passphrase_locked") {
        throw new Error("secret vault is locked; passphrase required");
      }
      secretKeys.add(keyId);
      if (!vm.ai_settings.registered_secret_keys.includes(keyId)) {
        vm.ai_settings.registered_secret_keys.push(keyId);
      }
      vm.configured_secret_keys = Array.from(secretKeys);
      emit({ event: "ai_settings_updated" });
      return { key_id: keyId };
    },
    async deleteApiKey(keyId) {
      if (vm.vault_status === "passphrase_locked") {
        throw new Error("secret vault is locked; passphrase required");
      }
      secretKeys.delete(keyId);
      vm.ai_settings.registered_secret_keys =
        vm.ai_settings.registered_secret_keys.filter((k) => k !== keyId);
      vm.configured_secret_keys = Array.from(secretKeys);
      emit({ event: "ai_settings_updated" });
    },
    async fetchProviderModels(kind) {
      return [...(MOCK_RECOMMENDED_MODELS[kind] ?? [])];
    },
    async setVaultPassphrase(passphrase) {
      vaultPassphrase = passphrase?.trim() || null;
      const nextStatus: VaultStatusMode = vaultPassphrase
        ? "passphrase_unlocked"
        : "os_master_key";
      vm.vault_status = nextStatus;
      emit({ event: "vault_status_changed", status: nextStatus });
      return {
        settings: structuredClone(vm.ai_settings),
        configured_secret_keys: Array.from(secretKeys),
        vault_status: nextStatus,
      };
    },
    async unlockSecretVault(passphrase) {
      if (vaultPassphrase && passphrase !== vaultPassphrase) {
        throw new Error("invalid vault passphrase");
      }
      vm.vault_status = "passphrase_unlocked";
      emit({ event: "vault_status_changed", status: "passphrase_unlocked" });
      return {
        settings: structuredClone(vm.ai_settings),
        configured_secret_keys: Array.from(secretKeys),
        vault_status: "passphrase_unlocked",
      };
    },
    async pickOpenFile() {
      return null;
    },
    async pickSaveFile() {
      return null;
    },
    async pickDiagnosticExportFile() {
      return null;
    },
    async exportDiagnosticReport(path) {
      return path;
    },
    async getDiagnosticReportJson() {
      return JSON.stringify(
        {
          report_schema_version: 1,
          exported_at: new Date().toISOString(),
          active_session_id: vm.active_session_id,
          last_ai_trace: vm.last_ai_trace,
          active_session_messages: vm.ai_chat_history,
        },
        null,
        2,
      );
    },
    async listenDomainEvents(handler) {
      listeners.add(handler);
      return () => {
        listeners.delete(handler);
      };
    },
  };
}

export function createDefaultClient(): HapClient {
  return isTauriRuntime() ? createTauriClient() : createInMemoryMockClient();
}
