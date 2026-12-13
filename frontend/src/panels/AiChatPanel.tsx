import { Fragment, useEffect, useRef, useState } from "react";
import type { QuestionCard, ThinkingEffort, ViewModel } from "../api/types";
import { useUiStore } from "../store/uiStore";
import { AiDiffPreviewCard } from "./AiDiffPreviewCard";

function formatElapsedSeconds(totalSeconds: number): string {
  const s = Math.max(0, Math.floor(totalSeconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}m ${rem}s`;
}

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
  thinkingEffort?: ThinkingEffort;
  onChangeThinkingEffort?: (effort: ThinkingEffort) => void;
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
  thinkingEffort = "medium",
  onChangeThinkingEffort,
}: AiChatPanelProps) {
  const [prompt, setPrompt] = useState("");
  const [selectedAnswers, setSelectedAnswers] = useState<
    Record<string, Record<string, string[]>>
  >({});
  const [customAnswers, setCustomAnswers] = useState<
    Record<string, Record<string, string>>
  >({});
  const [questionPages, setQuestionPages] = useState<Record<string, number>>({});
  const [elapsedSecs, setElapsedSecs] = useState(0);
  const aiProgressSteps = useUiStore((s) => s.aiProgressSteps);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const timelineRef = useRef<HTMLDivElement | null>(null);
  const { ai_state, pending_ai_diff, ai_settings, ai_chat_history } = viewModel;

  const activeProfile = ai_settings.profiles.find(
    (p) => p.id === ai_settings.active_profile_id,
  );

  useEffect(() => {
    if (!aiBusy) {
      setElapsedSecs(0);
      return;
    }
    setElapsedSecs(0);
    const timer = window.setInterval(() => {
      setElapsedSecs((prev) => prev + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [aiBusy]);

  useEffect(() => {
    const el = timelineRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [ai_chat_history.length, aiBusy, pending_ai_diff]);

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

      <div ref={timelineRef} className="ai-chat-timeline" aria-label="AI会話履歴">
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
                  currentPage={questionPages[msg.id] ?? 0}
                  onPageChange={(page) =>
                    setQuestionPages((prev) => ({ ...prev, [msg.id]: page }))
                  }
                  selections={selectedAnswers[msg.id] ?? {}}
                  customInputs={customAnswers[msg.id] ?? {}}
                  onChangeCustomInput={(qId, text) => {
                    setCustomAnswers((prev) => ({
                      ...prev,
                      [msg.id]: {
                        ...(prev[msg.id] ?? {}),
                        [qId]: text,
                      },
                    }));
                  }}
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
                    if (!q.multi_select && msg.questions) {
                      const curPage = questionPages[msg.id] ?? 0;
                      if (curPage + 1 < msg.questions.length) {
                        setQuestionPages((prev) => ({
                          ...prev,
                          [msg.id]: curPage + 1,
                        }));
                      }
                    }
                  }}
                  onSubmitAll={() => {
                    if (aiBusy || !msg.questions) return;
                    const msgMap = selectedAnswers[msg.id] ?? {};
                    const customMap = customAnswers[msg.id] ?? {};
                    if (msg.questions.length === 1) {
                      const q = msg.questions[0];
                      const custom = (customMap[q.id] ?? "").trim();
                      const picked = msgMap[q.id] ?? [];
                      const ans = custom
                        ? custom
                        : picked.length > 0
                          ? picked.join(", ")
                          : "おまかせ";
                      onSubmitPrompt(`${q.question}: ${ans}`);
                      return;
                    }
                    const lines = msg.questions.map((q) => {
                      const custom = (customMap[q.id] ?? "").trim();
                      const picked = msgMap[q.id] ?? [];
                      const parts = [...picked];
                      if (custom) {
                        if (q.multi_select) {
                          parts.push(custom);
                        } else {
                          return `- ${q.question}: ${custom}`;
                        }
                      }
                      const ans =
                        parts.length > 0 ? parts.join(", ") : "おまかせ";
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
        {aiBusy && (
          <div className="ai-thinking-card" role="status" aria-live="polite">
            <div className="ai-thinking-header">
              <span className="ai-thinking-dot" aria-hidden="true" />
              <span className="ai-thinking-title">
                思考中... · {formatElapsedSeconds(elapsedSecs)}
              </span>
            </div>
            <ul className="ai-thinking-steps">
              <li className="step-done">✓ 設計コンテキスト・ロック情報を収集</li>
              {aiProgressSteps.length > 0 ? (
                aiProgressSteps.map((step, idx) => {
                  const isLast = idx === aiProgressSteps.length - 1;
                  return (
                    <li
                      key={`${idx}-${step}`}
                      className={isLast ? "step-active" : "step-done"}
                    >
                      {isLast ? "●" : "✓"} {step}
                    </li>
                  );
                })
              ) : (
                <li className="step-active">
                  ●{" "}
                  {activeProfile
                    ? `${activeProfile.model_name} で回答・間取り案を生成中`
                    : "モデルで回答・間取り案を生成中"}
                </li>
              )}
            </ul>
          </div>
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
        <div className="ai-prompt-footer">
          <div className="ai-effort-wrap">
            <select
              aria-label="思考の深さ"
              className="ai-effort-select"
              value={thinkingEffort}
              disabled={aiBusy}
              onChange={(e) =>
                onChangeThinkingEffort?.(e.target.value as ThinkingEffort)
              }
            >
              <option value="low">Low</option>
              <option value="medium">Medium</option>
              <option value="high">High</option>
              <option value="extra_high">Extra High</option>
            </select>
          </div>
          {aiBusy ? (
            <button
              type="button"
              className="ai-stop-btn"
              onClick={onCancelPrompt}
            >
              ■ 生成を停止
            </button>
          ) : (
            <button type="submit" disabled={prompt.trim().length === 0}>
              AI提案を生成
            </button>
          )}
        </div>
      </form>
    </div>
  );
}

interface QuestionCardsWidgetProps {
  msgId: string;
  questions: QuestionCard[];
  disabled: boolean;
  currentPage: number;
  onPageChange: (page: number) => void;
  selections: Record<string, string[]>;
  customInputs: Record<string, string>;
  onChangeCustomInput: (qId: string, text: string) => void;
  onToggleOption: (q: QuestionCard, label: string) => void;
  onSubmitAll: () => void;
}

function QuestionCardsWidget({
  msgId,
  questions,
  disabled,
  currentPage,
  onPageChange,
  selections,
  customInputs,
  onChangeCustomInput,
  onToggleOption,
  onSubmitAll,
}: QuestionCardsWidgetProps) {
  const safePage = Math.max(0, Math.min(currentPage, questions.length - 1));
  const q = questions[safePage];
  if (!q) return null;

  const picked = selections[q.id] ?? [];
  const customVal = customInputs[q.id] ?? "";
  const isSingleInstant = questions.length === 1 && !q.multi_select;
  const optionsWithFallback = q.options.some((o) => o.label.includes("おまかせ"))
    ? q.options
    : [...q.options, { label: "おまかせ", description: null }];

  const unansweredIndices = questions
    .map((item, idx) =>
      (selections[item.id]?.length ?? 0) > 0 ||
      (customInputs[item.id] ?? "").trim().length > 0
        ? -1
        : idx,
    )
    .filter((idx) => idx >= 0);
  const allAnswered = unansweredIndices.length === 0;

  return (
    <div className="question-cards" aria-label="AIからの選択質問">
      <div className="question-card">
        <div className="question-card-header">
          <span className="question-card-title">{q.question}</span>
          {questions.length > 1 && (
            <div className="question-pagination">
              <button
                type="button"
                className="question-page-btn"
                aria-label="前の質問"
                disabled={safePage === 0}
                onClick={() => onPageChange(safePage - 1)}
              >
                ‹
              </button>
              <span className="question-page-indicator">
                {safePage + 1} / {questions.length}
              </span>
              <button
                type="button"
                className="question-page-btn"
                aria-label="次の質問"
                disabled={safePage >= questions.length - 1}
                onClick={() => onPageChange(safePage + 1)}
              >
                ›
              </button>
            </div>
          )}
        </div>

        <div className="question-options-list">
          {optionsWithFallback.map((opt, idx) => {
            const active =
              (q.multi_select || customVal.trim() === "") &&
              picked.includes(opt.label);
            return (
              <button
                key={`${msgId}-${q.id}-${opt.label}`}
                type="button"
                disabled={disabled}
                aria-pressed={active}
                className={`question-option-row ${active ? "selected" : ""}`}
                title={opt.description ?? undefined}
                onClick={() => onToggleOption(q, opt.label)}
              >
                <span className="question-option-num">{idx + 1}</span>
                <span className="question-option-label">{opt.label}</span>
                {active && <span className="question-option-check">✓</span>}
              </button>
            );
          })}
        </div>

        <input
          type="text"
          className="question-custom-input"
          aria-label={`${q.question}の自由入力`}
          placeholder="自由入力（その他の回答を入力...）"
          value={customVal}
          disabled={disabled}
          onChange={(e) => onChangeCustomInput(q.id, e.target.value)}
          onKeyDown={(e) => {
            if (
              e.key === "Enter" &&
              !e.nativeEvent.isComposing &&
              e.keyCode !== 229
            ) {
              e.preventDefault();
              if (safePage + 1 < questions.length) {
                onPageChange(safePage + 1);
              } else if (allAnswered) {
                onSubmitAll();
              } else if (unansweredIndices.length > 0) {
                onPageChange(unansweredIndices[0]);
              }
            }
          }}
        />
      </div>

      {(!isSingleInstant || customVal.trim().length > 0) && (
        <div className="question-card-footer">
          {!allAnswered && unansweredIndices.length > 0 && (
            <button
              type="button"
              className="question-jump-btn"
              onClick={() => onPageChange(unansweredIndices[0])}
            >
              未回答へ ({unansweredIndices[0] + 1}/{questions.length})
            </button>
          )}
          <button
            type="button"
            className="question-submit-btn"
            disabled={disabled || !allAnswered}
            onClick={onSubmitAll}
          >
            {allAnswered
              ? "選択した回答を送信"
              : `選択した回答を送信 (残り${unansweredIndices.length}問)`}
          </button>
        </div>
      )}
    </div>
  );
}
