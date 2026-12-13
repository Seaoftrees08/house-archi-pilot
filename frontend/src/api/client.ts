import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AiSettings,
  AiSettingsViewDto,
  DomainEvent,
  ModuleGrid,
  SecretRef,
  TauriDispatchResponse,
  ThinkingEffort,
  UiCommand,
  ViewModel,
} from "./types";

export interface HapClient {
  getViewModel(): Promise<ViewModel>;
  dispatchCommand(command: UiCommand): Promise<TauriDispatchResponse>;
  submitAiPrompt(
    prompt: string,
    thinkingEffort?: ThinkingEffort,
  ): Promise<TauriDispatchResponse>;
  cancelAiPrompt(): Promise<boolean>;
  getAiSettings(): Promise<AiSettingsViewDto>;
  updateAiSettings(settings: AiSettings): Promise<AiSettingsViewDto>;
  storeApiKey(keyId: string, apiKey: string): Promise<SecretRef>;
  deleteApiKey(keyId: string): Promise<void>;
  pickOpenFile(): Promise<string | null>;
  pickSaveFile(defaultName?: string | null): Promise<string | null>;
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
    submitAiPrompt: (prompt, thinkingEffort) =>
      invoke<TauriDispatchResponse>("submit_ai_prompt", {
        prompt,
        thinking_effort: thinkingEffort ?? "medium",
      }),
    cancelAiPrompt: () => invoke<boolean>("cancel_ai_prompt"),
    getAiSettings: () => invoke<AiSettingsViewDto>("get_ai_settings"),
    updateAiSettings: (settings) =>
      invoke<AiSettingsViewDto>("update_ai_settings", { settings }),
    storeApiKey: (keyId, apiKey) =>
      invoke<SecretRef>("store_api_key", { key_id: keyId, api_key: apiKey }),
    deleteApiKey: (keyId) =>
      invoke<void>("delete_api_key", { key_id: keyId }),
    pickOpenFile: () => invoke<string | null>("pick_open_file"),
    pickSaveFile: (defaultName = null) =>
      invoke<string | null>("pick_save_file", { default_name: defaultName }),
    listenDomainEvents: async (handler) => {
      const unlisten = await listen<DomainEvent>("hap://domain-event", (event) => {
        handler(event.payload);
      });
      return unlisten;
    },
  };
}

export function createDefaultMockViewModel(
  name = "Untitled Project",
  grid: ModuleGrid = { kind: "shaku910" },
): ViewModel {
  const floor1Id = "00000000-0000-4000-8000-000000000001";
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
    },
    configured_secret_keys: [],
    last_ai_trace: null,
    ai_chat_history: [],
  };
}

/** ブラウザ単体プレビューおよびテスト用の最小インメモリクライアント。 */
export function createInMemoryMockClient(initial?: ViewModel): HapClient {
  let vm: ViewModel = initial
    ? structuredClone(initial)
    : createDefaultMockViewModel();
  const secretKeys = new Set<string>(vm.configured_secret_keys);
  const listeners = new Set<(ev: DomainEvent) => void>();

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
    async submitAiPrompt(prompt) {
      vm.ai_chat_history.push({
        id: crypto.randomUUID(),
        role: "user",
        text: prompt,
        timestamp: new Date().toISOString(),
      });
      const ev: DomainEvent = {
        event: "ai_state_changed",
        state_name: "escalated",
      };
      vm.ai_state = {
        state: "escalated",
        run_id: "mock-run",
        reason: "モッククライアントでは実LLM通信を行いません",
        diagnostics: [],
      };
      vm.ai_chat_history.push({
        id: crypto.randomUUID(),
        role: "assistant",
        text: "モッククライアントでは実LLM通信を行いません",
        run_id: "mock-run",
        outcome: "escalated",
        timestamp: new Date().toISOString(),
      });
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
      };
    },
    async updateAiSettings(settings) {
      vm.ai_settings = structuredClone(settings);
      emit({ event: "ai_settings_updated" });
      return {
        settings: structuredClone(vm.ai_settings),
        configured_secret_keys: Array.from(secretKeys),
      };
    },
    async storeApiKey(keyId) {
      secretKeys.add(keyId);
      if (!vm.ai_settings.registered_secret_keys.includes(keyId)) {
        vm.ai_settings.registered_secret_keys.push(keyId);
      }
      vm.configured_secret_keys = Array.from(secretKeys);
      emit({ event: "ai_settings_updated" });
      return { key_id: keyId };
    },
    async deleteApiKey(keyId) {
      secretKeys.delete(keyId);
      vm.ai_settings.registered_secret_keys =
        vm.ai_settings.registered_secret_keys.filter((k) => k !== keyId);
      vm.configured_secret_keys = Array.from(secretKeys);
      emit({ event: "ai_settings_updated" });
    },
    async pickOpenFile() {
      return null;
    },
    async pickSaveFile() {
      return null;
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
