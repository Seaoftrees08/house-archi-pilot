import { Fragment, useEffect, useRef, useState } from "react";
import type { QuestionCard, ViewModel } from "../api/types";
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

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const tokens = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return tokens.map((tok, i) => {
    if (tok.startsWith("**") && tok.endsWith("**") && tok.length > 4) {
      return <strong key={i}>{tok.slice(2, -2)}</strong>;
    }
    if (tok.startsWith("`") && tok.endsWith("`") && tok.length > 2) {
      return (
        <code key={i} className="md-inline-code">
          {tok.slice(1, -1)}
        </code>
      );
    }
    return <Fragment key={i}>{tok}</Fragment>;
  });
}

function renderSafeMarkdown(text: string): React.ReactNode {
  const lines = text.split(/\r?\n/);
  return (
    <div className="md-body">
      {lines.map((line, idx) => {
        const headingMatch = line.match(/^(#{1,3})\s+(.*)$/);
        if (headingMatch) {
          return (
            <div key={idx} className="md-heading">
              {renderInlineMarkdown(headingMatch[2])}
            </div>
          );
        }
        const bulletMatch = line.match(/^\s*[-*]\s+(.*)$/);
        if (bulletMatch) {
          return (
            <div key={idx} className="md-list-item">
              <span aria-hidden="true">• </span>
              <span>{renderInlineMarkdown(bulletMatch[1])}</span>
            </div>
          );
        }
        const orderedMatch = line.match(/^\s*(\d+)\.\s+(.*)$/);
        if (orderedMatch) {
          return (
            <div key={idx} className="md-list-item">
              <span>{orderedMatch[1]}. </span>
              <span>{renderInlineMarkdown(orderedMatch[2])}</span>
            </div>
          );
        }
        if (line.trim() === "") {
          return <div key={idx} className="md-spacer" />;
        }
        return (
          <div key={idx} className="md-paragraph">
            {renderInlineMarkdown(line)}
          </div>
        );
      })}
    </div>
  );
}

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
  const [selectedAnswers, setSelectedAnswers] = useState<
    Record<string, Record<string, string[]>>
  >({});
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const { ai_state, pending_ai_diff, ai_settings, ai_chat_history } = viewModel;

  const activeProfile = ai_settings.profiles.find(
    (p) => p.id === ai_settings.active_profile_id,
  );

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 200)}px`;
  }, [prompt]);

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
              <div className="ai-chat-text">
                {msg.role === "assistant"
                  ? renderSafeMarkdown(msg.text)
                  : msg.text}
              </div>
              {msg.questions && msg.questions.length > 0 && (
                <QuestionCardsWidget
                  msgId={msg.id}
                  questions={msg.questions}
                  disabled={aiBusy}
                  selections={selectedAnswers[msg.id] ?? {}}
                  onToggleOption={(q: QuestionCard, label: string) => {
                    if (aiBusy) return;
                    if (msg.questions?.length === 1 && !q.multi_select) {
                      onSubmitPrompt(`${q.question}: ${label}`);
                      return;
                    }
                    setSelectedAnswers((prev) => {
                      const msgMap = prev[msg.id] ?? {};
                      const cur = msgMap[q.id] ?? [];
                      const nextForQ = q.multi_select
                        ? cur.includes(label)
                          ? cur.filter((x) => x !== label)
                          : [...cur, label]
                        : [label];
                      return {
                        ...prev,
                        [msg.id]: {
                          ...msgMap,
                          [q.id]: nextForQ,
                        },
                      };
                    });
                  }}
                  onSubmitAll={() => {
                    if (aiBusy || !msg.questions) return;
                    const msgMap = selectedAnswers[msg.id] ?? {};
                    const lines = msg.questions.map((q) => {
                      const picked = msgMap[q.id];
                      const ans =
                        picked && picked.length > 0
                          ? picked.join(", ")
                          : "おまかせ";
                      return `- ${q.question}: ${ans}`;
                    });
                    onSubmitPrompt(lines.join("\n"));
                  }}
                />
              )}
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
          ref={textareaRef}
          aria-label="AIへの設計指示"
          placeholder="例: 1Fに6帖の和室を追加して (Enterで送信 / Shift+Enterで改行)"
          rows={1}
          value={prompt}
          disabled={aiBusy}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (
              e.key === "Enter" &&
              !e.shiftKey &&
              !e.nativeEvent.isComposing &&
              e.keyCode !== 229
            ) {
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

interface QuestionCardsWidgetProps {
  msgId: string;
  questions: QuestionCard[];
  disabled: boolean;
  selections: Record<string, string[]>;
  onToggleOption: (q: QuestionCard, label: string) => void;
  onSubmitAll: () => void;
}

function QuestionCardsWidget({
  msgId,
  questions,
  disabled,
  selections,
  onToggleOption,
  onSubmitAll,
}: QuestionCardsWidgetProps) {
  const isSingleInstant = questions.length === 1 && !questions[0].multi_select;
  return (
    <div className="question-cards" aria-label="AIからの選択質問">
      {questions.map((q) => {
        const picked = selections[q.id] ?? [];
        const optionsWithFallback = q.options.some((o) =>
          o.label.includes("おまかせ"),
        )
          ? q.options
          : [...q.options, { label: "おまかせ", description: null }];
        return (
          <div key={`${msgId}-${q.id}`} className="question-card">
            <div className="question-card-title">{q.question}</div>
            <div className="question-options">
              {optionsWithFallback.map((opt) => {
                const active = picked.includes(opt.label);
                return (
                  <button
                    key={opt.label}
                    type="button"
                    disabled={disabled}
                    aria-pressed={active}
                    className={`question-option-btn ${active ? "selected" : ""}`}
                    title={opt.description ?? undefined}
                    onClick={() => onToggleOption(q, opt.label)}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        );
      })}
      {!isSingleInstant && (
        <button
          type="button"
          className="question-submit-btn"
          disabled={disabled}
          onClick={onSubmitAll}
        >
          選択した回答を送信
        </button>
      )}
    </div>
  );
}
