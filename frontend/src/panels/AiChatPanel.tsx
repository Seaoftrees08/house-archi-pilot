import { useState } from "react";
import type { ViewModel } from "../api/types";
import { AiDiffPreviewCard } from "./AiDiffPreviewCard";

interface AiChatPanelProps {
  viewModel: ViewModel;
  aiBusy: boolean;
  proposalBusy: boolean;
  aiError: string | null;
  onSubmitPrompt: (prompt: string) => void;
  onCancelPrompt: () => void;
  onApproveProposal: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onRejectProposal: (runId: string) => void;
  onOpenSettings: () => void;
}

const QUICK_PROMPTS = [
  "家族4人・3LDKの要件を整理して提案して",
  "1F に 16 帖の LDK と水回りを配置",
];

export function AiChatPanel({
  viewModel,
  aiBusy,
  proposalBusy,
  aiError,
  onSubmitPrompt,
  onCancelPrompt,
  onApproveProposal,
  onRejectProposal,
  onOpenSettings,
}: AiChatPanelProps) {
  const [prompt, setPrompt] = useState("");
  const { ai_state, pending_ai_diff, ai_settings, ai_chat_history } = viewModel;

  const activeProfile = ai_settings.profiles.find(
    (p) => p.id === ai_settings.active_profile_id,
  );

  const submitCurrentPrompt = () => {
    const trimmed = prompt.trim();
    if (!trimmed || aiBusy) return;
    onSubmitPrompt(trimmed);
    setPrompt("");
  };

  return (
    <div className="panel-section ai-chat-panel">
      <div className="panel-title-row">
        <h3>AI アシスタント</h3>
        <button type="button" onClick={onOpenSettings}>
          BYOK設定
        </button>
      </div>

      <div className="ai-profile-badge">
        利用中:{" "}
        {activeProfile
          ? `${activeProfile.display_name} (${activeProfile.model_name})`
          : "未設定"}
      </div>

      <div className="ai-status-box">
        <span>状態: {ai_state.state}</span>
        {aiBusy && (
          <button type="button" onClick={onCancelPrompt}>
            キャンセル
          </button>
        )}
      </div>

      <div className="ai-chat-timeline" aria-label="AI会話履歴">
        {ai_chat_history.length === 0 ? (
          <div className="ai-quick-prompts">
            <p className="muted-text">
              自然言語での要件相談や、間取りの生成・修正指示ができます。
            </p>
            <div className="quick-chip-list">
              {QUICK_PROMPTS.map((example) => (
                <button
                  key={example}
                  type="button"
                  className="quick-chip-btn"
                  onClick={() => setPrompt(example)}
                >
                  {example}
                </button>
              ))}
            </div>
          </div>
        ) : (
          ai_chat_history.map((msg) => (
            <div
              key={msg.id}
              className={`ai-chat-msg ${msg.role === "user" ? "user" : "assistant"}`}
            >
              <div className="ai-chat-role">
                {msg.role === "user" ? "あなた" : "AI"}
                {msg.outcome && (
                  <span className={`ai-outcome-badge ${msg.outcome}`}>
                    {msg.outcome}
                  </span>
                )}
              </div>
              <div className="ai-chat-text">{msg.text}</div>
              {msg.diagnostics && msg.diagnostics.length > 0 && (
                <ul className="ai-chat-diagnostics">
                  {msg.diagnostics.map((d, idx) => (
                    <li key={idx}>{d}</li>
                  ))}
                </ul>
              )}
            </div>
          ))
        )}
      </div>

      {aiError && (
        <div className="error-banner" role="alert">
          {aiError}
        </div>
      )}

      {ai_state.state === "escalated" && (
        <div className="error-banner" role="alert">
          <strong>AI提案停止 (Escalated):</strong> {ai_state.reason}
          {ai_state.diagnostics.length > 0 && (
            <ul>
              {ai_state.diagnostics.map((d, i) => (
                <li key={i}>{d}</li>
              ))}
            </ul>
          )}
        </div>
      )}

      {pending_ai_diff && (
        <AiDiffPreviewCard
          pending={pending_ai_diff}
          busy={proposalBusy}
          onApprove={onApproveProposal}
          onReject={onRejectProposal}
        />
      )}

      <form
        className="ai-prompt-form"
        onSubmit={(e) => {
          e.preventDefault();
          submitCurrentPrompt();
        }}
      >
        <textarea
          aria-label="AIへの設計指示"
          placeholder="例: 1Fに6帖の和室を追加して (Ctrl+Enterで送信)"
          rows={3}
          value={prompt}
          disabled={aiBusy}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
              e.preventDefault();
              submitCurrentPrompt();
            }
          }}
        />
        <button type="submit" disabled={aiBusy || prompt.trim().length === 0}>
          {aiBusy ? "生成中..." : "AI提案を生成"}
        </button>
      </form>
    </div>
  );
}
