import type { LockTarget, PatchBatch, ViewModel } from "../api/types";
import { AiChatPanel } from "../panels/AiChatPanel";
import { PropertiesPanel } from "../panels/PropertiesPanel";
import { useUiStore } from "../store/uiStore";

interface RightSidebarProps {
  viewModel: ViewModel;
  aiBusy: boolean;
  proposalBusy: boolean;
  aiError: string | null;
  onSubmitAiPrompt: (prompt: string) => void;
  onCancelAiPrompt: () => void;
  onApproveProposal: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onRejectProposal: (runId: string) => void;
  onApplyHumanPatch: (batch: PatchBatch) => void;
  onSetLock: (target: LockTarget, locked: boolean) => void;
  onOpenSettings: () => void;
}

export function RightSidebar({
  viewModel,
  aiBusy,
  proposalBusy,
  aiError,
  onSubmitAiPrompt,
  onCancelAiPrompt,
  onApproveProposal,
  onRejectProposal,
  onApplyHumanPatch,
  onSetLock,
  onOpenSettings,
}: RightSidebarProps) {
  const rightSidebarTab = useUiStore((s) => s.rightSidebarTab);
  const setRightSidebarTab = useUiStore((s) => s.setRightSidebarTab);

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
      </div>

      <div className="sidebar-body">
        {rightSidebarTab === "ai_chat" ? (
          <AiChatPanel
            viewModel={viewModel}
            aiBusy={aiBusy}
            proposalBusy={proposalBusy}
            aiError={aiError}
            onSubmitPrompt={onSubmitAiPrompt}
            onCancelPrompt={onCancelAiPrompt}
            onApproveProposal={onApproveProposal}
            onRejectProposal={onRejectProposal}
            onOpenSettings={onOpenSettings}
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
