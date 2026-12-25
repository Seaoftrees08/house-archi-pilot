import { Fragment, useEffect, useId, useMemo, useRef, useState } from "react";
import type {
  AiSessionSummaryDto,
  AiSettings,
  QuestionCard,
  SelectedElementProperties,
  ThinkingEffort,
  ViewModel,
} from "../api/types";
import { useUiStore } from "../store/uiStore";
import { AiActivityGroup } from "../components/AiActivityGroup";
import { AiDiffPreviewCard } from "./AiDiffPreviewCard";
import { ReviewModelPickerModal } from "./ReviewModelPickerModal";

function isSafeHttpsUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "https:";
  } catch {
    return false;
  }
}

function formatCitationHost(raw: string): string {
  try {
    return new URL(raw).hostname;
  } catch {
    return "";
  }
}

function formatSelectedBadgeLabel(
  sel: SelectedElementProperties | null,
  viewModel: ViewModel,
): string | null {
  if (!sel) return null;
  const floorNameOf = (fid: string) =>
    viewModel.floorplan.floors.find((f) => f.id === fid)?.name ?? "";
  switch (sel.kind) {
    case "room": {
      const pts = sel.room.polygon;
      let area = 0;
      for (let i = 0; i < pts.length; i++) {
        const a = pts[i];
        const b = pts[(i + 1) % pts.length];
        area += a.x * b.y - b.x * a.y;
      }
      const tatami = Math.abs(area) / 2_000_000 / 1.6562;
      return `${floorNameOf(sel.floor_id)} ${sel.room.name} (${tatami.toFixed(1)}畳)`;
    }
    case "wall":
      return `${floorNameOf(sel.floor_id)} 壁`;
    case "opening":
      return `${floorNameOf(sel.floor_id)} 建具`;
    case "stair":
      return `${floorNameOf(sel.floor_id)} 階段`;
    case "column":
      return `${floorNameOf(sel.floor_id)} 柱`;
    case "floor":
      return sel.name;
    case "site":
      return "敷地";
    case "roof":
      return "屋根";
    default:
      return null;
  }
}

function sessionStatusBadge(session: AiSessionSummaryDto): {
  label: string;
  tone: string;
} {
  if (session.is_running) {
    return { label: "思考中", tone: "running" };
  }
  if (session.has_pending_diff) {
    return { label: "承認待ち", tone: "pending" };
  }
  if (session.ai_state.state === "escalated") {
    return { label: "停止", tone: "escalated" };
  }
  return { label: "アイドル", tone: "idle" };
}

interface AiChatPanelProps {
  viewModel: ViewModel;
  aiBusy: boolean;
  runningSessionIds?: Record<string, boolean>;
  proposalBusy: boolean;
  aiError: string | null;
  onSubmitPrompt: (
    prompt: string,
    sessionId?: string,
    profileId?: string | null,
    includeSelection?: boolean,
  ) => void;
  onCancelPrompt: (sessionId?: string) => void;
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
  onRejectProposal: (runId: string, reason?: string) => void;
  onRequestReview?: (sessionId: string, reviewerProfileId?: string | null) => void;
  onUpdateAiSettings?: (settings: AiSettings) => Promise<void>;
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
  runningSessionIds = {},
  proposalBusy,
  aiError,
  onSubmitPrompt,
  onCancelPrompt,
  onCreateSession,
  onSwitchSession,
  onDeleteSession,
  onUpdateSessionConfig,
  onUnlockSecretVault,
  onApproveProposal,
  onRejectProposal,
  onRequestReview,
  onUpdateAiSettings,
  onOpenSettings,
  thinkingEffort = "medium",
  onChangeThinkingEffort,
}: AiChatPanelProps) {
  const [prompt, setPrompt] = useState("");
  const [reviewPickerOpen, setReviewPickerOpen] = useState(false);
  const [selectionExcludedForKey, setSelectionExcludedForKey] = useState<
    string | null
  >(null);
  const diffPreviewMode = useUiStore((s) => s.diffPreviewMode);
  const setDiffPreviewMode = useUiStore((s) => s.setDiffPreviewMode);
  const [selectedAnswers, setSelectedAnswers] = useState<
    Record<string, Record<string, string[]>>
  >({});
  const [customAnswers, setCustomAnswers] = useState<
    Record<string, Record<string, string>>
  >({});
  const [questionPages, setQuestionPages] = useState<Record<string, number>>({});
  const [elapsedSecs, setElapsedSecs] = useState(0);
  const [sessionsMenuOpen, setSessionsMenuOpen] = useState(false);
  const [modelPickerOpen, setModelPickerOpen] = useState(false);
  const [modelFilter, setModelFilter] = useState("");
  const [vaultPassInput, setVaultPassInput] = useState("");
  const [vaultUnlockErr, setVaultUnlockErr] = useState<string | null>(null);

  const modelPickerId = useId();
  const sessionsMenuId = useId();

  const sessions = viewModel.ai_sessions ?? [];
  const activeSessionId = viewModel.active_session_id || "default";
  const activeSession = sessions.find((s) => s.session_id === activeSessionId);

  const aiActivities = useUiStore(
    (s) => s.aiActivitiesBySession[activeSessionId] ?? EMPTY_ACTIVITIES,
  );
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const timelineRef = useRef<HTMLDivElement | null>(null);

  const {
    ai_state,
    pending_ai_diff,
    ai_settings,
    ai_chat_history,
    vault_status,
  } = viewModel;

  const isActiveSessionRunning =
    Boolean(runningSessionIds[activeSessionId]) ||
    Boolean(activeSession?.is_running) ||
    (aiBusy && !Object.keys(runningSessionIds).length);

  const otherRunningCount = sessions.filter(
    (s) =>
      s.session_id !== activeSessionId &&
      (s.is_running || Boolean(runningSessionIds[s.session_id])),
  ).length;

  const effectiveProfileId =
    activeSession?.profile_id ?? ai_settings.active_profile_id;
  const activeProfile = ai_settings.profiles.find(
    (p) => p.id === effectiveProfileId,
  );
  const effectiveThinkingEffort =
    activeSession?.thinking_effort ?? thinkingEffort;

  const filteredProfiles = useMemo(() => {
    const q = modelFilter.trim().toLowerCase();
    if (!q) return ai_settings.profiles;
    return ai_settings.profiles.filter(
      (p) =>
        p.model_name.toLowerCase().includes(q) ||
        p.display_name.toLowerCase().includes(q) ||
        p.kind.toLowerCase().includes(q),
    );
  }, [ai_settings.profiles, modelFilter]);

  useEffect(() => {
    if (!isActiveSessionRunning) {
      setElapsedSecs(0);
      return;
    }
    setElapsedSecs(0);
    const timer = window.setInterval(() => {
      setElapsedSecs((prev) => prev + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [isActiveSessionRunning, activeSessionId]);

  useEffect(() => {
    const el = timelineRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [
    ai_chat_history.length,
    aiActivities.length,
    isActiveSessionRunning,
    pending_ai_diff,
    activeSessionId,
  ]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 200)}px`;
  }, [prompt]);

  const selectedKey = JSON.stringify(viewModel.properties.selection);
  const selectedBadgeLabel =
    selectionExcludedForKey === selectedKey
      ? null
      : formatSelectedBadgeLabel(
          viewModel.properties.selected_properties,
          viewModel,
        );

  const submitCurrentPrompt = () => {
    const trimmed = prompt.trim();
    if (!trimmed || isActiveSessionRunning) return;
    const includeSel =
      Boolean(selectedBadgeLabel) && selectionExcludedForKey !== selectedKey;
    onSubmitPrompt(trimmed, activeSessionId, activeProfile?.id ?? null, includeSel);
    setPrompt("");
  };

  return (
    <div className="panel-section ai-chat-panel">
      {/* VS Code Chat View Header */}
      <div className="panel-title-row ai-chat-header">
        <h3>AI チャット</h3>
        <div className="ai-header-actions">
          {onCreateSession && (
            <button
              type="button"
              className="ai-header-btn"
              aria-label="新しいチャット"
              title="新しいチャットを開始"
              onClick={() => {
                setSessionsMenuOpen(false);
                onCreateSession();
              }}
            >
              + 新規
            </button>
          )}
          <button
            type="button"
            className="ai-header-btn"
            aria-label="BYOK設定"
            title="プロバイダ・BYOK設定"
            onClick={onOpenSettings}
          >
            ⚙
          </button>
        </div>
      </div>

      {/* Sessions Switcher Bar */}
      <div className="ai-session-bar">
        <button
          type="button"
          className="ai-session-switcher-btn"
          aria-expanded={sessionsMenuOpen}
          aria-controls={sessionsMenuId}
          aria-label="セッション切替"
          onClick={() => setSessionsMenuOpen((v) => !v)}
        >
          <span className="ai-session-title-text">
            ▾ {activeSession?.title ?? "新しいチャット"}
          </span>
          <span className="ai-session-badges">
            {activeSession && (
              <span
                className={`ai-session-badge ${sessionStatusBadge(activeSession).tone}`}
              >
                {sessionStatusBadge(activeSession).label}
              </span>
            )}
            {otherRunningCount > 0 && (
              <span
                className="ai-session-bg-badge"
                title="他セッションがバックグラウンドで実行中"
              >
                ⏳ 他{otherRunningCount}件実行中
              </span>
            )}
          </span>
        </button>

        {sessionsMenuOpen && (
          <div
            id={sessionsMenuId}
            className="ai-session-dropdown"
            aria-label="チャットセッション一覧"
          >
            {sessions.map((sess) => {
              const badge = sessionStatusBadge(sess);
              const isCurrent = sess.session_id === activeSessionId;
              const isBusy =
                sess.is_running || Boolean(runningSessionIds[sess.session_id]);
              return (
                <div
                  key={sess.session_id}
                  className={`ai-session-item ${isCurrent ? "active" : ""}`}
                >
                  <button
                    type="button"
                    className="ai-session-select-btn"
                    onClick={() => {
                      setSessionsMenuOpen(false);
                      onSwitchSession?.(sess.session_id);
                    }}
                  >
                    <span className="ai-session-item-title">{sess.title}</span>
                    <span className={`ai-session-badge ${badge.tone}`}>
                      {isBusy ? "思考中" : badge.label}
                    </span>
                  </button>
                  {onDeleteSession && sessions.length > 1 && !isBusy && (
                    <button
                      type="button"
                      className="ai-session-delete-btn"
                      aria-label={`${sess.title} を削除`}
                      onClick={() => onDeleteSession(sess.session_id)}
                    >
                      ×
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {vault_status === "passphrase_locked" && (
        <div className="ai-vault-lock-banner" role="alert">
          <div>暗号化ストアがロック中です。解除するとAPIキーを利用できます。</div>
          {onUnlockSecretVault && (
            <form
              className="modal-inline-row"
              onSubmit={async (e) => {
                e.preventDefault();
                const pass = vaultPassInput;
                setVaultPassInput("");
                setVaultUnlockErr(null);
                if (!pass) return;
                try {
                  await onUnlockSecretVault(pass);
                } catch (err) {
                  setVaultUnlockErr(String(err));
                }
              }}
            >
              <input
                type="password"
                aria-label="Vaultロック解除パスフレーズ"
                value={vaultPassInput}
                onChange={(e) => setVaultPassInput(e.target.value)}
                placeholder="パスフレーズを入力"
              />
              <button type="submit">解除</button>
            </form>
          )}
          {vaultUnlockErr && (
            <div className="muted-text">{vaultUnlockErr}</div>
          )}
        </div>
      )}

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
              {msg.role === "assistant" &&
                msg.activities &&
                msg.activities.length > 0 && (
                  <AiActivityGroup
                    items={msg.activities}
                    running={false}
                    defaultExpanded={false}
                  />
                )}
              <div className="ai-chat-text">
                {msg.role === "assistant"
                  ? renderSafeMarkdown(msg.text)
                  : msg.text}
              </div>
              {msg.questions && msg.questions.length > 0 && (
                <QuestionCardsWidget
                  msgId={msg.id}
                  questions={msg.questions}
                  disabled={isActiveSessionRunning}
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
                    if (isActiveSessionRunning) return;
                    if (msg.questions?.length === 1 && !q.multi_select) {
                      onSubmitPrompt(
                        `${q.question}: ${label}`,
                        activeSessionId,
                        activeProfile?.id ?? null,
                      );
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
                    if (isActiveSessionRunning || !msg.questions) return;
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
                      onSubmitPrompt(
                        `${q.question}: ${ans}`,
                        activeSessionId,
                        activeProfile?.id ?? null,
                      );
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
                    onSubmitPrompt(
                      lines.join("\n"),
                      activeSessionId,
                      activeProfile?.id ?? null,
                    );
                  }}
                />
              )}
              {msg.role === "assistant" &&
                msg.citations &&
                msg.citations.length > 0 && (
                  <div className="ai-chat-citations" aria-label="参照元">
                    <div className="ai-chat-citations-label">参照元</div>
                    <ul className="ai-chat-citations-list">
                      {msg.citations.map((cite, idx) => {
                        const safe = isSafeHttpsUrl(cite.url);
                        const host = safe ? formatCitationHost(cite.url) : "";
                        return (
                          <li key={`${cite.url}-${idx}`}>
                            {safe ? (
                              <a
                                href={cite.url}
                                target="_blank"
                                rel="noopener noreferrer"
                                title={cite.snippet ?? cite.url}
                              >
                                {cite.title || cite.url}
                              </a>
                            ) : (
                              <span
                                className="ai-citation-unsafe"
                                title="HTTPS 以外のURLのためリンクを無効化しています"
                              >
                                {cite.title || cite.url}
                              </span>
                            )}
                            {host && (
                              <span className="ai-citation-host">{host}</span>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                  </div>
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
        {isActiveSessionRunning && (
          <AiActivityGroup
            items={aiActivities}
            running={true}
            elapsedSecs={elapsedSecs}
          />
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
          currentDesignBrief={viewModel.design_brief ?? null}
          busy={proposalBusy}
          reviewBusy={isActiveSessionRunning}
          canRequestReview={ai_settings.profiles.length > 0}
          diffPreviewMode={diffPreviewMode}
          onChangeDiffPreviewMode={setDiffPreviewMode}
          onApprove={onApproveProposal}
          onReject={onRejectProposal}
          onRequestReview={
            onRequestReview ? () => setReviewPickerOpen(true) : undefined
          }
        />
      )}

      <ReviewModelPickerModal
        open={reviewPickerOpen && Boolean(pending_ai_diff)}
        profiles={ai_settings.profiles}
        designerProfileId={
          pending_ai_diff?.designer_profile_id ?? effectiveProfileId ?? null
        }
        defaultReviewerProfileId={ai_settings.reviewer_profile_id ?? null}
        onCancel={() => setReviewPickerOpen(false)}
        onConfirm={async (selectedId, saveAsDefault) => {
          setReviewPickerOpen(false);
          if (saveAsDefault && onUpdateAiSettings) {
            try {
              await onUpdateAiSettings({
                ...ai_settings,
                reviewer_profile_id: selectedId,
              });
            } catch {
              // 既定候補の保存に失敗しても今回分のレビュー実行は続行
            }
          }
          onRequestReview?.(activeSessionId, selectedId);
        }}
      />

      {selectedBadgeLabel && (
        <div className="ai-selection-badge" data-testid="ai-selection-badge">
          <span>選択中: {selectedBadgeLabel}</span>
          <button
            type="button"
            aria-label="選択要素コンテキストを解除"
            onClick={() => setSelectionExcludedForKey(selectedKey)}
          >
            ×
          </button>
        </div>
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
          disabled={isActiveSessionRunning}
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
          <div className="ai-footer-pickers">
            <div className="ai-model-picker-wrap">
              <button
                type="button"
                className="ai-model-picker-btn"
                aria-label="モデルを選択"
                aria-expanded={modelPickerOpen}
                aria-controls={modelPickerId}
                disabled={isActiveSessionRunning}
                onClick={() => setModelPickerOpen((v) => !v)}
              >
                ▾{" "}
                {activeProfile
                  ? activeProfile.model_name
                  : "モデル未設定"}
              </button>
              {modelPickerOpen && (
                <div
                  id={modelPickerId}
                  className="ai-model-picker-popover"
                  aria-label="モデルピッカー"
                >
                  <div role="search">
                    <input
                      type="search"
                      aria-label="モデルを検索"
                      value={modelFilter}
                      onChange={(e) => setModelFilter(e.target.value)}
                      placeholder="モデルを検索..."
                    />
                  </div>
                  <div className="ai-model-picker-list">
                    {filteredProfiles.length === 0 ? (
                      <div className="muted-text ai-model-picker-empty">
                        登録済みプロファイルがありません
                      </div>
                    ) : (
                      filteredProfiles.map((p) => (
                        <button
                          key={p.id}
                          type="button"
                          className={`ai-model-picker-option ${
                            p.id === activeProfile?.id ? "selected" : ""
                          }`}
                          onClick={() => {
                            setModelPickerOpen(false);
                            setModelFilter("");
                            onUpdateSessionConfig?.(activeSessionId, p.id, null);
                          }}
                        >
                          <span className="ai-model-name">{p.model_name}</span>
                          <span className="ai-model-provider">{p.display_name}</span>
                        </button>
                      ))
                    )}
                  </div>
                  <button
                    type="button"
                    className="ai-model-manage-btn"
                    onClick={() => {
                      setModelPickerOpen(false);
                      onOpenSettings();
                    }}
                  >
                    モデル・BYOK設定を管理...
                  </button>
                </div>
              )}
            </div>

            <div className="ai-effort-wrap">
              <select
                aria-label="思考の深さ"
                className="ai-effort-select"
                value={effectiveThinkingEffort}
                disabled={isActiveSessionRunning}
                onChange={(e) => {
                  const next = e.target.value as ThinkingEffort;
                  onChangeThinkingEffort?.(next);
                  onUpdateSessionConfig?.(activeSessionId, null, next);
                }}
              >
                <option value="low">Low</option>
                <option value="medium">Medium</option>
                <option value="high">High</option>
                <option value="extra_high">Extra High</option>
              </select>
            </div>
          </div>

          {isActiveSessionRunning ? (
            <button
              type="button"
              className="ai-stop-btn"
              onClick={() => onCancelPrompt(activeSessionId)}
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

const EMPTY_ACTIVITIES: import("../api/types").AiActivityItem[] = [];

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
