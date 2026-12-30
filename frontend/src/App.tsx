import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createDefaultClient, type HapClient } from "./api/client";
import type {
  AiSettings,
  CalculationKind,
  Diagnostic,
  LockTarget,
  PatchBatch,
  ProviderKind,
  ThinkingEffort,
  UiCommand,
  ViewModel,
} from "./api/types";
import { FloorplanCanvas } from "./canvas/FloorplanCanvas";
import {
  buildAddFloorBatch,
  buildRemoveSelectionBatch,
} from "./canvas/patchBuilder";
import { ActivityBar } from "./layout/ActivityBar";
import { BottomPanel } from "./layout/BottomPanel";
import { LeftSidebar } from "./layout/LeftSidebar";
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
  const [runningSessionIds, setRunningSessionIds] = useState<
    Record<string, boolean>
  >({});
  const [proposalBusy, setProposalBusy] = useState(false);
  const [aiError, setAiError] = useState<string | null>(null);
  const [thinkingEffort, setThinkingEffort] =
    useState<ThinkingEffort>("medium");
  const vmSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const aiBusy = Object.values(runningSessionIds).some(Boolean);

  const activeMainTab = useUiStore((s) => s.activeMainTab);
  const leftSidebarOpen = useUiStore((s) => s.leftSidebarOpen);
  const leftSidebarWidthPx = useUiStore((s) => s.leftSidebarWidthPx);
  const rightSidebarOpen = useUiStore((s) => s.rightSidebarOpen);
  const rightSidebarWidthPx = useUiStore((s) => s.rightSidebarWidthPx);
  const bottomPanelOpen = useUiStore((s) => s.bottomPanelOpen);
  const bottomPanelHeightPx = useUiStore((s) => s.bottomPanelHeightPx);
  const settingsOpen = useUiStore((s) => s.settingsOpen);
  const setActiveMainTab = useUiStore((s) => s.setActiveMainTab);
  const setLeftSidebarWidthPx = useUiStore((s) => s.setLeftSidebarWidthPx);
  const setRightSidebarWidthPx = useUiStore((s) => s.setRightSidebarWidthPx);
  const setBottomPanelHeightPx = useUiStore((s) => s.setBottomPanelHeightPx);
  const setSettingsOpen = useUiStore((s) => s.setSettingsOpen);
  const panToMm = useUiStore((s) => s.panToMm);
  const setHighlightedTargetId = useUiStore((s) => s.setHighlightedTargetId);
  const setStatusMessage = useUiStore((s) => s.setStatusMessage);
  const upsertAiActivity = useUiStore((s) => s.upsertAiActivity);
  const clearAiActivities = useUiStore((s) => s.clearAiActivities);

  const applyLatestViewModel = useCallback((vm: ViewModel, seq: number) => {
    if (!mountedRef.current || seq < vmSeqRef.current) {
      return;
    }
    vmSeqRef.current = seq;
    setViewModel(vm);
  }, []);

  const refreshViewModel = useCallback(async () => {
    const seq = ++vmSeqRef.current;
    try {
      const vm = await client.getViewModel();
      applyLatestViewModel(vm, seq);
    } catch (err) {
      if (mountedRef.current) {
        setStatusMessage(String(err));
      }
    }
  }, [applyLatestViewModel, client, setStatusMessage]);

  useEffect(() => {
    mountedRef.current = true;
    void refreshViewModel();
    let unlisten: (() => void) | null = null;
    void client
      .listenDomainEvents((ev) => {
        if (!mountedRef.current) return;
        if (ev.event === "ai_activity_updated") {
          upsertAiActivity(ev.item, ev.session_id);
          return;
        }
        if (ev.event === "error_occurred") {
          setStatusMessage(ev.message);
        }
        void refreshViewModel();
      })
      .then((fn) => {
        if (mountedRef.current) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch((err) => {
        if (mountedRef.current) {
          setStatusMessage(String(err));
        }
      });
    return () => {
      mountedRef.current = false;
      if (unlisten) unlisten();
    };
  }, [client, upsertAiActivity, refreshViewModel, setStatusMessage]);

  const sendCommand = useCallback(
    async (command: UiCommand, rethrow = false) => {
      const seq = ++vmSeqRef.current;
      try {
        const resp = await client.dispatchCommand(command);
        applyLatestViewModel(resp.view_model, seq);
        setStatusMessage(null);
        return resp;
      } catch (err) {
        const msg = String(err);
        if (mountedRef.current) {
          setStatusMessage(msg);
        }
        if (rethrow) {
          throw err;
        }
        return null;
      }
    },
    [applyLatestViewModel, client, setStatusMessage],
  );

  const confirmDiscardIfDirty = useCallback(() => {
    if (!viewModel?.properties.is_dirty) return true;
    if (typeof window !== "undefined" && typeof window.confirm === "function") {
      return window.confirm("未保存の変更があります。破棄して続行しますか？");
    }
    return true;
  }, [viewModel?.properties.is_dirty]);

  const handleNewProject = useCallback(async () => {
    if (!confirmDiscardIfDirty()) return;
    const grid = viewModel?.properties.module_grid ?? { kind: "shaku910" };
    const resp = await sendCommand({
      command: "new_project",
      name: "Untitled Project",
      grid,
    });
    if (resp) setAiError(null);
  }, [confirmDiscardIfDirty, sendCommand, viewModel]);

  const handleOpenProject = useCallback(async () => {
    if (!confirmDiscardIfDirty()) return;
    try {
      const path = await client.pickOpenFile();
      if (!path) return;
      const resp = await sendCommand({ command: "open_project", path });
      if (resp) setAiError(null);
    } catch (err) {
      setStatusMessage(String(err));
    }
  }, [client, confirmDiscardIfDirty, sendCommand, setStatusMessage]);

  const handleSaveProject = useCallback(async () => {
    try {
      const existing = viewModel?.properties.current_file_path;
      const targetPath =
        existing ??
        (await client.pickSaveFile(
          `${viewModel?.properties.project_name ?? "project"}.hap-savefile`,
        ));
      if (!targetPath) return;
      const resp = await sendCommand({ command: "save_project", path: targetPath });
      if (resp) setStatusMessage(`保存しました: ${targetPath}`);
    } catch (err) {
      setStatusMessage(String(err));
    }
  }, [client, sendCommand, setStatusMessage, viewModel]);

  const handleExportDiagnostics = useCallback(async () => {
    try {
      const stamp = new Date().toISOString().replace(/[:.]/g, "-");
      const defaultName = `hap-diagnostics-${stamp}.json`;
      if (client.pickDiagnosticExportFile && client.exportDiagnosticReport) {
        const targetPath = await client.pickDiagnosticExportFile(defaultName);
        if (!targetPath) return;
        const savedPath = await client.exportDiagnosticReport(targetPath);
        setStatusMessage(`診断ログを保存しました: ${savedPath}`);
        return;
      }
      if (client.getDiagnosticReportJson) {
        const json = await client.getDiagnosticReportJson();
        const blob = new Blob([json], { type: "application/json;charset=utf-8" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = defaultName;
        a.click();
        URL.revokeObjectURL(url);
        setStatusMessage(`診断ログをダウンロードしました: ${defaultName}`);
      }
    } catch (err) {
      setStatusMessage(`診断ログの保存に失敗しました: ${String(err)}`);
    }
  }, [client, setStatusMessage]);

  const handleCopyDiagnostics = useCallback(async () => {
    try {
      if (!client.getDiagnosticReportJson) return;
      const json = await client.getDiagnosticReportJson();
      await navigator.clipboard.writeText(json);
      setStatusMessage("診断JSONをクリップボードへコピーしました");
    } catch (err) {
      setStatusMessage(`診断JSONのコピーに失敗しました: ${String(err)}`);
    }
  }, [client, setStatusMessage]);

  const handleSubmitAiPrompt = useCallback(
    async (
      prompt: string,
      sessionId?: string,
      profileId?: string | null,
      includeSelection?: boolean,
    ) => {
      const targetSid =
        sessionId ?? viewModel?.active_session_id ?? "default";
      const seq = ++vmSeqRef.current;
      clearAiActivities(targetSid);
      setRunningSessionIds((prev) => ({ ...prev, [targetSid]: true }));
      setAiError(null);
      try {
        const currentActiveSid = viewModel?.active_session_id ?? "default";
        const resp =
          targetSid !== currentActiveSid ||
          profileId ||
          includeSelection !== undefined
            ? await client.submitAiPrompt(
                prompt,
                thinkingEffort,
                targetSid,
                profileId ?? null,
                includeSelection ?? true,
              )
            : await client.submitAiPrompt(prompt, thinkingEffort);
        applyLatestViewModel(resp.view_model, seq);
      } catch (err) {
        if (mountedRef.current) {
          setAiError(String(err));
        }
      } finally {
        if (mountedRef.current) {
          setRunningSessionIds((prev) => {
            const next = { ...prev };
            delete next[targetSid];
            return next;
          });
          clearAiActivities(targetSid);
        }
      }
    },
    [
      applyLatestViewModel,
      clearAiActivities,
      client,
      thinkingEffort,
      viewModel?.active_session_id,
    ],
  );

  const handleCancelAiPrompt = useCallback(
    async (sessionId?: string) => {
      try {
        await client.cancelAiPrompt(
          sessionId ?? viewModel?.active_session_id ?? null,
        );
        await refreshViewModel();
      } catch (err) {
        setStatusMessage(String(err));
      }
    },
    [client, refreshViewModel, setStatusMessage, viewModel?.active_session_id],
  );

  const handleRequestAiReview = useCallback(
    async (sessionId: string, reviewerProfileId?: string | null) => {
      if (!client.requestAiReview) return;
      const seq = ++vmSeqRef.current;
      clearAiActivities(sessionId);
      setRunningSessionIds((prev) => ({ ...prev, [sessionId]: true }));
      setAiError(null);
      try {
        const resp = await client.requestAiReview(
          sessionId,
          reviewerProfileId ?? null,
        );
        applyLatestViewModel(resp.view_model, seq);
      } catch (err) {
        if (mountedRef.current) {
          setAiError(String(err));
        }
      } finally {
        if (mountedRef.current) {
          setRunningSessionIds((prev) => {
            const next = { ...prev };
            delete next[sessionId];
            return next;
          });
          clearAiActivities(sessionId);
        }
      }
    },
    [applyLatestViewModel, clearAiActivities, client],
  );

  const handleCreateSession = useCallback(async () => {
    if (!client.createAiSession) return;
    const seq = ++vmSeqRef.current;
    try {
      const resp = await client.createAiSession(null, null);
      applyLatestViewModel(resp.view_model, seq);
      setAiError(null);
    } catch (err) {
      setStatusMessage(String(err));
    }
  }, [applyLatestViewModel, client, setStatusMessage]);

  const handleSwitchSession = useCallback(
    async (sessionId: string) => {
      if (!client.switchAiSession) return;
      const seq = ++vmSeqRef.current;
      try {
        const resp = await client.switchAiSession(sessionId);
        applyLatestViewModel(resp.view_model, seq);
        setAiError(null);
      } catch (err) {
        setStatusMessage(String(err));
      }
    },
    [applyLatestViewModel, client, setStatusMessage],
  );

  const handleDeleteSession = useCallback(
    async (sessionId: string) => {
      if (!client.deleteAiSession) return;
      const seq = ++vmSeqRef.current;
      try {
        const resp = await client.deleteAiSession(sessionId);
        applyLatestViewModel(resp.view_model, seq);
      } catch (err) {
        setStatusMessage(String(err));
      }
    },
    [applyLatestViewModel, client, setStatusMessage],
  );

  const handleUpdateSessionConfig = useCallback(
    async (
      sessionId: string,
      profileId: string | null,
      effort: ThinkingEffort | null,
    ) => {
      if (!client.updateAiSessionConfig) return;
      const seq = ++vmSeqRef.current;
      try {
        const resp = await client.updateAiSessionConfig(
          sessionId,
          profileId,
          effort,
        );
        applyLatestViewModel(resp.view_model, seq);
      } catch (err) {
        setStatusMessage(String(err));
      }
    },
    [applyLatestViewModel, client, setStatusMessage],
  );

  const handleApproveProposal = useCallback(
    async (
      runId: string,
      idempotencyKey: string,
      expectedBaseRevision: number,
    ) => {
      if (proposalBusy) return;
      setProposalBusy(true);
      setAiError(null);
      try {
        await sendCommand(
          {
            command: "approve_ai_proposal",
            run_id: runId,
            idempotency_key: idempotencyKey,
            expected_base_revision: expectedBaseRevision,
          },
          true,
        );
      } catch (err) {
        const msg = String(err);
        if (msg.toLowerCase().includes("revision conflict")) {
          setAiError("モデルが更新されたため AI 提案を再生成してください");
        } else {
          setAiError(msg);
        }
      } finally {
        if (mountedRef.current) {
          setProposalBusy(false);
        }
      }
    },
    [proposalBusy, sendCommand],
  );

  const handleRejectProposal = useCallback(
    async (runId: string, reason?: string) => {
      if (proposalBusy) return;
      setProposalBusy(true);
      setAiError(null);
      try {
        await sendCommand({
          command: "reject_ai_proposal",
          run_id: runId,
          reason: reason ?? null,
        });
      } finally {
        if (mountedRef.current) {
          setProposalBusy(false);
        }
      }
    },
    [proposalBusy, sendCommand],
  );

  const handleApplyHumanPatch = useCallback(
    async (batch: PatchBatch) => {
      return await sendCommand({ command: "apply_human_patch", batch });
    },
    [sendCommand],
  );

  const handleAddFloor = useCallback(async () => {
    if (!viewModel) return;
    const prevIds = new Set(viewModel.floorplan.floors.map((f) => f.id));
    const batch = buildAddFloorBatch(viewModel.floorplan.floors);
    const resp = await handleApplyHumanPatch(batch);
    const added = resp?.view_model.floorplan.floors.find(
      (f) => !prevIds.has(f.id),
    );
    if (added) {
      await sendCommand({ command: "set_active_floor", floor_id: added.id });
    }
  }, [handleApplyHumanPatch, sendCommand, viewModel]);

  const handleDeleteSelected = useCallback(async () => {
    if (!viewModel?.properties.selected_properties) return;
    const activeFloor =
      viewModel.floorplan.floors.find(
        (f) => f.id === viewModel.properties.active_floor_id,
      ) ?? viewModel.floorplan.floors[0];
    if (!activeFloor) return;

    const batch = buildRemoveSelectionBatch(
      viewModel.properties.selected_properties,
      activeFloor,
    );
    if (!batch) {
      setStatusMessage("ロック中の要素または建具が含まれるため削除できません");
      return;
    }
    await handleApplyHumanPatch(batch);
  }, [handleApplyHumanPatch, setStatusMessage, viewModel]);

  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      const target = ev.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (
        tag === "input" ||
        tag === "textarea" ||
        tag === "select" ||
        target?.isContentEditable
      ) {
        return;
      }

      const mod = ev.ctrlKey || ev.metaKey;
      if (mod && ev.key.toLowerCase() === "z" && !ev.shiftKey) {
        ev.preventDefault();
        void sendCommand({ command: "undo" });
        return;
      }
      if (
        (mod && ev.key.toLowerCase() === "y") ||
        (mod && ev.shiftKey && ev.key.toLowerCase() === "z")
      ) {
        ev.preventDefault();
        void sendCommand({ command: "redo" });
        return;
      }
      if (mod && ev.key.toLowerCase() === "s") {
        ev.preventDefault();
        void handleSaveProject();
        return;
      }
      if (ev.key === "Delete" || ev.key === "Backspace") {
        if (viewModel?.properties.selected_properties) {
          ev.preventDefault();
          void handleDeleteSelected();
        }
        return;
      }
      if (ev.key === "Escape") {
        useUiStore.getState().setActiveTool("select");
        return;
      }

      const floors = viewModel?.floorplan.floors ?? [];
      if (floors.length > 0 && ev.altKey && !ev.ctrlKey && !ev.metaKey) {
        const digit = Number(ev.key);
        if (Number.isInteger(digit) && digit >= 1 && digit <= 9) {
          const targetFloor =
            floors.find((f) => f.floor_index === digit) ?? floors[digit - 1];
          if (targetFloor) {
            ev.preventDefault();
            void sendCommand({
              command: "set_active_floor",
              floor_id: targetFloor.id,
            });
          }
          return;
        }
      }
      if (
        floors.length > 1 &&
        !ev.altKey &&
        !ev.ctrlKey &&
        !ev.metaKey &&
        (ev.key === "PageUp" || ev.key === "PageDown")
      ) {
        const curIdx = floors.findIndex(
          (f) => f.id === viewModel?.properties.active_floor_id,
        );
        if (curIdx >= 0) {
          const nextIdx =
            ev.key === "PageUp"
              ? Math.min(floors.length - 1, curIdx + 1)
              : Math.max(0, curIdx - 1);
          if (nextIdx !== curIdx) {
            ev.preventDefault();
            void sendCommand({
              command: "set_active_floor",
              floor_id: floors[nextIdx].id,
            });
          }
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    handleDeleteSelected,
    handleSaveProject,
    sendCommand,
    viewModel?.floorplan.floors,
    viewModel?.properties.active_floor_id,
    viewModel?.properties.selected_properties,
  ]);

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

  const handleFetchProviderModels = useCallback(
    async (
      kind: ProviderKind,
      endpointUrl: string | null,
      profileId: string | null,
      apiKey: string | null,
    ) => {
      if (!client.fetchProviderModels) return [];
      return await client.fetchProviderModels(
        kind,
        endpointUrl,
        profileId,
        apiKey,
      );
    },
    [client],
  );

  const handleSetVaultPassphrase = useCallback(
    async (passphrase: string | null) => {
      if (!client.setVaultPassphrase) return;
      await client.setVaultPassphrase(passphrase);
      await refreshViewModel();
    },
    [client, refreshViewModel],
  );

  const handleUnlockSecretVault = useCallback(
    async (passphrase: string) => {
      if (!client.unlockSecretVault) return;
      await client.unlockSecretVault(passphrase);
      await refreshViewModel();
    },
    [client, refreshViewModel],
  );

  const handleTriggerCalculation = useCallback(
    async (kind: CalculationKind) => {
      const resp = await sendCommand({
        command: "trigger_heavy_calculation",
        kind,
      });
      if (resp) {
        setStatusMessage("重量計算ジョブをキューに追加しました (Milestone 3枠)");
      }
    },
    [sendCommand, setStatusMessage],
  );

  const startPaneResize = useCallback(
    (
      kind: "left" | "right" | "bottom",
      e: React.PointerEvent<HTMLDivElement>,
    ) => {
      e.preventDefault();
      const startPos = kind === "bottom" ? e.clientY : e.clientX;
      const initial =
        kind === "left"
          ? leftSidebarWidthPx
          : kind === "right"
            ? rightSidebarWidthPx
            : bottomPanelHeightPx;

      const onMove = (ev: PointerEvent) => {
        if (kind === "left") {
          setLeftSidebarWidthPx(initial + (ev.clientX - startPos));
        } else if (kind === "right") {
          setRightSidebarWidthPx(initial - (ev.clientX - startPos));
        } else {
          setBottomPanelHeightPx(initial - (ev.clientY - startPos));
        }
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    },
    [
      bottomPanelHeightPx,
      leftSidebarWidthPx,
      rightSidebarWidthPx,
      setBottomPanelHeightPx,
      setLeftSidebarWidthPx,
      setRightSidebarWidthPx,
    ],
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
        onAddFloor={() => void handleAddFloor()}
      />

      <div className="workbench-main">
        <ActivityBar
          onTriggerCalculation={(k) => void handleTriggerCalculation(k)}
        />

        {leftSidebarOpen && (
          <>
            <div
              className="pane-slot"
              style={{ width: `${leftSidebarWidthPx}px` }}
            >
              <LeftSidebar
                viewModel={viewModel}
                onSelectElement={(target) =>
                  void sendCommand({ command: "select_element", target })
                }
                onSelectFloor={(floorId) =>
                  void sendCommand({
                    command: "set_active_floor",
                    floor_id: floorId,
                  })
                }
                onAddFloor={() => void handleAddFloor()}
                onApplyHumanPatch={(b) => void handleApplyHumanPatch(b)}
                onDispatchCommand={(cmd) => void sendCommand(cmd)}
              />
            </div>
            <div
              className="resizer-v"
              role="separator"
              aria-orientation="vertical"
              aria-label="左サイドバーリサイズ"
              onPointerDown={(e) => startPaneResize("left", e)}
            />
          </>
        )}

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

          {bottomPanelOpen && (
            <>
              <div
                className="resizer-h"
                role="separator"
                aria-orientation="horizontal"
                aria-label="下部パネルリサイズ"
                onPointerDown={(e) => startPaneResize("bottom", e)}
              />
              <div
                className="bottom-slot"
                style={{ height: `${bottomPanelHeightPx}px` }}
              >
                <BottomPanel
                  viewModel={viewModel}
                  onJumpToDiagnostic={(d) => void handleJumpToDiagnostic(d)}
                  onRequestAiFix={(d) => {
                    useUiStore.getState().setRightSidebarOpen(true);
                    useUiStore.getState().setRightSidebarTab("ai_chat");
                    void handleSubmitAiPrompt(
                      `診断 [${d.rule_id}]「${d.message}」を解消する修正案を提案してください。`,
                    );
                  }}
                  onExportDiagnostics={() => void handleExportDiagnostics()}
                  onCopyDiagnostics={() => void handleCopyDiagnostics()}
                />
              </div>
            </>
          )}
        </div>

        {rightSidebarOpen && (
          <>
            <div
              className="resizer-v"
              role="separator"
              aria-orientation="vertical"
              aria-label="右サイドバーリサイズ"
              onPointerDown={(e) => startPaneResize("right", e)}
            />
            <div
              className="pane-slot"
              style={{ width: `${rightSidebarWidthPx}px` }}
            >
              <RightSidebar
                viewModel={viewModel}
                aiBusy={aiBusy}
                runningSessionIds={runningSessionIds}
                proposalBusy={proposalBusy}
                aiError={aiError}
                onSubmitAiPrompt={(p, sid, pid, incSel) =>
                  void handleSubmitAiPrompt(p, sid, pid, incSel)
                }
                onCancelAiPrompt={(sid) => void handleCancelAiPrompt(sid)}
                onCreateSession={() => void handleCreateSession()}
                onSwitchSession={(sid) => void handleSwitchSession(sid)}
                onDeleteSession={(sid) => void handleDeleteSession(sid)}
                onUpdateSessionConfig={(sid, pid, eff) =>
                  void handleUpdateSessionConfig(sid, pid, eff)
                }
                onUnlockSecretVault={handleUnlockSecretVault}
                onApproveProposal={(r, k, rev) =>
                  void handleApproveProposal(r, k, rev)
                }
                onRejectProposal={(r, reason) =>
                  void handleRejectProposal(r, reason)
                }
                onRequestAiReview={
                  client.requestAiReview
                    ? (sid, revId) => void handleRequestAiReview(sid, revId)
                    : undefined
                }
                onUpdateAiSettings={handleUpdateAiSettings}
                onApplyHumanPatch={(b) => void handleApplyHumanPatch(b)}
                onSetLock={(t, l) => void handleSetLock(t, l)}
                onOpenSettings={() => setSettingsOpen(true)}
                thinkingEffort={thinkingEffort}
                onChangeThinkingEffort={setThinkingEffort}
              />
            </div>
          </>
        )}
      </div>

      <StatusBar viewModel={viewModel} />

      <AiSettingsModal
        open={settingsOpen}
        aiSettings={viewModel.ai_settings}
        configuredSecretKeys={viewModel.configured_secret_keys}
        vaultStatus={viewModel.vault_status}
        onClose={() => setSettingsOpen(false)}
        onUpdateSettings={handleUpdateAiSettings}
        onStoreApiKey={handleStoreApiKey}
        onDeleteApiKey={handleDeleteApiKey}
        onFetchProviderModels={handleFetchProviderModels}
        onSetVaultPassphrase={handleSetVaultPassphrase}
        onUnlockSecretVault={handleUnlockSecretVault}
      />
    </div>
  );
}

export default App;
