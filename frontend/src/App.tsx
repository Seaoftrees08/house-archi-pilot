import { useCallback, useEffect, useMemo, useState } from "react";
import { createDefaultClient, type HapClient } from "./api/client";
import type {
  AiSettings,
  CalculationKind,
  Diagnostic,
  LockTarget,
  PatchBatch,
  UiCommand,
  ViewModel,
} from "./api/types";
import { FloorplanCanvas } from "./canvas/FloorplanCanvas";
import { ActivityBar } from "./layout/ActivityBar";
import { BottomPanel } from "./layout/BottomPanel";
import { RightSidebar } from "./layout/RightSidebar";
import { StatusBar } from "./layout/StatusBar";
import { TopToolbar } from "./layout/TopToolbar";
import { AiSettingsModal } from "./panels/AiSettingsModal";
import { SiteConfigTab } from "./panels/SiteConfigTab";
import { useUiStore } from "./store/uiStore";

interface AppProps {
  client?: HapClient;
}

export function App({ client: providedClient }: AppProps) {
  const client = useMemo(
    () => providedClient ?? createDefaultClient(),
    [providedClient],
  );
  const [viewModel, setViewModel] = useState<ViewModel | null>(null);
  const [aiBusy, setAiBusy] = useState(false);
  const [aiError, setAiError] = useState<string | null>(null);

  const activeMainTab = useUiStore((s) => s.activeMainTab);
  const settingsOpen = useUiStore((s) => s.settingsOpen);
  const setActiveMainTab = useUiStore((s) => s.setActiveMainTab);
  const setSettingsOpen = useUiStore((s) => s.setSettingsOpen);
  const panToMm = useUiStore((s) => s.panToMm);
  const setHighlightedTargetId = useUiStore((s) => s.setHighlightedTargetId);
  const setStatusMessage = useUiStore((s) => s.setStatusMessage);

  const refreshViewModel = useCallback(async () => {
    const vm = await client.getViewModel();
    setViewModel(vm);
  }, [client]);

  useEffect(() => {
    let active = true;
    void client.getViewModel().then((vm) => {
      if (active) setViewModel(vm);
    });
    let unlisten: (() => void) | null = null;
    void client
      .listenDomainEvents((ev) => {
        if (!active) return;
        if (ev.event === "error_occurred") {
          setStatusMessage(ev.message);
        }
        void client.getViewModel().then((vm) => {
          if (active) setViewModel(vm);
        });
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [client, setStatusMessage]);

  const sendCommand = useCallback(
    async (command: UiCommand) => {
      try {
        const resp = await client.dispatchCommand(command);
        setViewModel(resp.view_model);
        setStatusMessage(null);
        return resp;
      } catch (err) {
        const msg = String(err);
        setStatusMessage(msg);
        throw err;
      }
    },
    [client, setStatusMessage],
  );

  const handleNewProject = useCallback(async () => {
    const grid = viewModel?.properties.module_grid ?? { kind: "shaku910" };
    await sendCommand({
      command: "new_project",
      name: "Untitled Project",
      grid,
    });
    setAiError(null);
  }, [sendCommand, viewModel]);

  const handleOpenProject = useCallback(async () => {
    const path = await client.pickOpenFile();
    if (!path) return;
    await sendCommand({ command: "open_project", path });
    setAiError(null);
  }, [client, sendCommand]);

  const handleSaveProject = useCallback(async () => {
    const existing = viewModel?.properties.current_file_path;
    const targetPath =
      existing ??
      (await client.pickSaveFile(
        `${viewModel?.properties.project_name ?? "project"}.hap-savefile`,
      ));
    if (!targetPath) return;
    await sendCommand({ command: "save_project", path: targetPath });
    setStatusMessage(`保存しました: ${targetPath}`);
  }, [client, sendCommand, setStatusMessage, viewModel]);

  const handleSubmitAiPrompt = useCallback(
    async (prompt: string) => {
      setAiBusy(true);
      setAiError(null);
      try {
        const resp = await client.submitAiPrompt(prompt);
        setViewModel(resp.view_model);
      } catch (err) {
        setAiError(String(err));
      } finally {
        setAiBusy(false);
      }
    },
    [client],
  );

  const handleCancelAiPrompt = useCallback(async () => {
    await client.cancelAiPrompt();
    await refreshViewModel();
  }, [client, refreshViewModel]);

  const handleApproveProposal = useCallback(
    async (
      runId: string,
      idempotencyKey: string,
      expectedBaseRevision: number,
    ) => {
      setAiError(null);
      try {
        await sendCommand({
          command: "approve_ai_proposal",
          run_id: runId,
          idempotency_key: idempotencyKey,
          expected_base_revision: expectedBaseRevision,
        });
      } catch (err) {
        const msg = String(err);
        if (msg.toLowerCase().includes("revision conflict")) {
          setAiError("モデルが更新されたため AI 提案を再生成してください");
        } else {
          setAiError(msg);
        }
      }
    },
    [sendCommand],
  );

  const handleRejectProposal = useCallback(
    async (runId: string) => {
      setAiError(null);
      await sendCommand({ command: "reject_ai_proposal", run_id: runId });
    },
    [sendCommand],
  );

  const handleApplyHumanPatch = useCallback(
    async (batch: PatchBatch) => {
      await sendCommand({ command: "apply_human_patch", batch });
    },
    [sendCommand],
  );

  const handleSetLock = useCallback(
    async (target: LockTarget, locked: boolean) => {
      await sendCommand({ command: "set_lock", target, locked });
    },
    [sendCommand],
  );

  const handleJumpToDiagnostic = useCallback(
    async (diag: Diagnostic) => {
      setActiveMainTab("floorplan");
      if (
        diag.floor_id &&
        diag.floor_id !== viewModel?.properties.active_floor_id
      ) {
        await sendCommand({
          command: "set_active_floor",
          floor_id: diag.floor_id,
        });
      }
      if (diag.location) {
        panToMm(diag.location);
      }
      setHighlightedTargetId(diag.target_ids[0] ?? null);
    },
    [
      panToMm,
      sendCommand,
      setActiveMainTab,
      setHighlightedTargetId,
      viewModel?.properties.active_floor_id,
    ],
  );

  const handleUpdateAiSettings = useCallback(
    async (settings: AiSettings) => {
      await client.updateAiSettings(settings);
      await refreshViewModel();
    },
    [client, refreshViewModel],
  );

  const handleStoreApiKey = useCallback(
    async (keyId: string, apiKey: string) => {
      await client.storeApiKey(keyId, apiKey);
      await refreshViewModel();
    },
    [client, refreshViewModel],
  );

  const handleDeleteApiKey = useCallback(
    async (keyId: string) => {
      await client.deleteApiKey(keyId);
      await refreshViewModel();
    },
    [client, refreshViewModel],
  );

  const handleTriggerCalculation = useCallback(
    async (kind: CalculationKind) => {
      await sendCommand({ command: "trigger_heavy_calculation", kind });
      setStatusMessage("重量計算ジョブをキューに追加しました (Milestone 3枠)");
    },
    [sendCommand, setStatusMessage],
  );

  if (!viewModel) {
    return <div className="loading-shell">読み込み中...</div>;
  }

  return (
    <div className="workbench-shell">
      <TopToolbar
        viewModel={viewModel}
        onNewProject={() => void handleNewProject()}
        onOpenProject={() => void handleOpenProject()}
        onSaveProject={() => void handleSaveProject()}
        onUndo={() => void sendCommand({ command: "undo" })}
        onRedo={() => void sendCommand({ command: "redo" })}
        onSelectFloor={(floorId) =>
          void sendCommand({ command: "set_active_floor", floor_id: floorId })
        }
      />

      <div className="workbench-main">
        <ActivityBar
          onTriggerCalculation={(k) => void handleTriggerCalculation(k)}
        />

        <div className="center-column">
          <div className="editor-tabs" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={activeMainTab === "floorplan"}
              className={`tab-btn ${activeMainTab === "floorplan" ? "active" : ""}`}
              onClick={() => setActiveMainTab("floorplan")}
            >
              2D間取り図
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeMainTab === "site"}
              className={`tab-btn ${activeMainTab === "site" ? "active" : ""}`}
              onClick={() => setActiveMainTab("site")}
            >
              敷地・配置条件
            </button>
          </div>

          <main className="editor-content">
            {activeMainTab === "floorplan" ? (
              <FloorplanCanvas
                viewModel={viewModel}
                onSelectElement={(target) =>
                  void sendCommand({ command: "select_element", target })
                }
                onApplyHumanPatch={(b) => void handleApplyHumanPatch(b)}
              />
            ) : (
              <SiteConfigTab
                viewModel={viewModel}
                onApplyHumanPatch={(b) => void handleApplyHumanPatch(b)}
              />
            )}
          </main>

          <BottomPanel
            viewModel={viewModel}
            onJumpToDiagnostic={(d) => void handleJumpToDiagnostic(d)}
          />
        </div>

        <RightSidebar
          viewModel={viewModel}
          aiBusy={aiBusy}
          aiError={aiError}
          onSubmitAiPrompt={(p) => void handleSubmitAiPrompt(p)}
          onCancelAiPrompt={() => void handleCancelAiPrompt()}
          onApproveProposal={(r, k, rev) =>
            void handleApproveProposal(r, k, rev)
          }
          onRejectProposal={(r) => void handleRejectProposal(r)}
          onApplyHumanPatch={(b) => void handleApplyHumanPatch(b)}
          onSetLock={(t, l) => void handleSetLock(t, l)}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      </div>

      <StatusBar viewModel={viewModel} />

      <AiSettingsModal
        open={settingsOpen}
        aiSettings={viewModel.ai_settings}
        configuredSecretKeys={viewModel.configured_secret_keys}
        onClose={() => setSettingsOpen(false)}
        onUpdateSettings={handleUpdateAiSettings}
        onStoreApiKey={handleStoreApiKey}
        onDeleteApiKey={handleDeleteApiKey}
      />
    </div>
  );
}

export default App;
