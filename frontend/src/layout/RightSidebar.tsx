import type {
  LockTarget,
  PatchBatch,
  ThinkingEffort,
  ViewModel,
} from "../api/types";
import { AiChatPanel } from "../panels/AiChatPanel";
import { PropertiesPanel } from "../panels/PropertiesPanel";
import { useUiStore } from "../store/uiStore";

interface RightSidebarProps {
  viewModel: ViewModel;
  aiBusy: boolean;
  runningSessionIds?: Record<string, boolean>;
  proposalBusy: boolean;
  aiError: string | null;
  onSubmitAiPrompt: (
    prompt: string,
    sessionId?: string,
    profileId?: string | null,
  ) => void;
  onCancelAiPrompt: (sessionId?: string) => void;
  onCreateSession?: () => void;
  onSwitchSession?: (sessionId: string) => void;
  onDeleteSession?: (sessionId: string) => void;
  onUpdateSessionConfig?: (
    sessionId: string,
    profileId: string | null,
    thinkingEffort: ThinkingEffort | null,
  ) => void;
  onUnlockSecretVault?: (passphrase: string) => Promise<void>;
  onApproveProposal: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onRejectProposal: (runId: string) => void;
  onRequestAiReview?: (sessionId: string) => void;
  onApplyHumanPatch: (batch: PatchBatch) => void;
  onSetLock: (target: LockTarget, locked: boolean) => void;
  onOpenSettings: () => void;
  thinkingEffort?: ThinkingEffort;
  onChangeThinkingEffort?: (effort: ThinkingEffort) => void;
}

export function RightSidebar({
  viewModel,
  aiBusy,
  runningSessionIds,
  proposalBusy,
  aiError,
  onSubmitAiPrompt,
  onCancelAiPrompt,
  onCreateSession,
  onSwitchSession,
  onDeleteSession,
  onUpdateSessionConfig,
  onUnlockSecretVault,
  onApproveProposal,
  onRejectProposal,
  onRequestAiReview,
  onApplyHumanPatch,
  onSetLock,
  onOpenSettings,
  thinkingEffort,
  onChangeThinkingEffort,
}: RightSidebarProps) {
  const rightSidebarTab = useUiStore((s) => s.rightSidebarTab);
  const setRightSidebarTab = useUiStore((s) => s.setRightSidebarTab);
  const setRightSidebarOpen = useUiStore((s) => s.setRightSidebarOpen);

  return (
    <aside className="right-sidebar" aria-label="インスペクタとAIパネル">
      <div className="tab-header" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={rightSidebarTab === "ai_chat"}
          className={`tab-btn ${rightSidebarTab === "ai_chat" ? "active" : ""}`}
          onClick={() => setRightSidebarTab("ai_chat")}
        >
          AI Chat
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={rightSidebarTab === "properties"}
          className={`tab-btn ${rightSidebarTab === "properties" ? "active" : ""}`}
          onClick={() => setRightSidebarTab("properties")}
        >
          Properties
        </button>
        <div className="tab-header-spacer" />
        <button
          type="button"
          className="pane-close-btn"
          title="右サイドバーを閉じる"
          aria-label="右サイドバーを閉じる"
          onClick={() => setRightSidebarOpen(false)}
        >
          ×
        </button>
      </div>

      <div className="sidebar-body">
        {rightSidebarTab === "ai_chat" ? (
          <AiChatPanel
            viewModel={viewModel}
            aiBusy={aiBusy}
            runningSessionIds={runningSessionIds}
            proposalBusy={proposalBusy}
            aiError={aiError}
            onSubmitPrompt={onSubmitPromptSafe(onSubmitAiPrompt)}
            onCancelPrompt={onCancelAiPrompt}
            onCreateSession={onCreateSession}
            onSwitchSession={onSwitchSession}
            onDeleteSession={onDeleteSession}
            onUpdateSessionConfig={onUpdateSessionConfig}
            onUnlockSecretVault={onUnlockSecretVault}
            onApproveProposal={onApproveProposal}
            onRejectProposal={onRejectProposal}
            onRequestReview={onRequestAiReview}
            onOpenSettings={onOpenSettings}
            thinkingEffort={thinkingEffort}
            onChangeThinkingEffort={onChangeThinkingEffort}
          />
        ) : (
          <PropertiesPanel
            viewModel={viewModel}
            onApplyHumanPatch={onApplyHumanPatch}
            onSetLock={onSetLock}
          />
        )}
      </div>
    </aside>
  );
}

function onSubmitPromptSafe(
  fn: (
    prompt: string,
    sessionId?: string,
    profileId?: string | null,
  ) => void,
) {
  return fn;
}
