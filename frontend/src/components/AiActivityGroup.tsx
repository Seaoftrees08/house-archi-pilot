import { useState } from "react";
import type { AiActivityItem } from "../api/types";

interface AiActivityGroupProps {
  items: AiActivityItem[];
  running?: boolean;
  elapsedSecs?: number;
  defaultExpanded?: boolean;
}

function formatSeconds(totalSeconds: number): string {
  const secs = Math.max(0, Math.floor(totalSeconds));
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${m}m ${rem}s`;
}

function formatTotalDuration(items: AiActivityItem[]): string | null {
  const totalMs = items.reduce((acc, item) => acc + (item.duration_ms ?? 0), 0);
  if (totalMs <= 0) return null;
  return formatSeconds(totalMs / 1000);
}

function statusSymbol(status: AiActivityItem["status"]): string {
  switch (status) {
    case "completed":
      return "✓";
    case "failed":
      return "!";
    case "running":
      return "●";
  }
}

export function AiActivityGroup({
  items,
  running = false,
  elapsedSecs = 0,
  defaultExpanded,
}: AiActivityGroupProps) {
  const [groupExpanded, setGroupExpanded] = useState(
    defaultExpanded ?? running,
  );
  const [prevRunning, setPrevRunning] = useState(running);
  if (running !== prevRunning) {
    setPrevRunning(running);
    if (!running) {
      setGroupExpanded(false);
    }
  }

  const activeThinkingId =
    items.find((i) => i.kind === "thinking" && i.status === "running")?.id ??
    null;
  const hasFinishedItem = items.some((i) => i.status !== "running");
  const [trackedThinkingId, setTrackedThinkingId] = useState<string | null>(
    activeThinkingId,
  );
  const [thinkingStartElapsed, setThinkingStartElapsed] = useState<number>(
    activeThinkingId && hasFinishedItem ? elapsedSecs : 0,
  );
  if (activeThinkingId !== trackedThinkingId) {
    setTrackedThinkingId(activeThinkingId);
    setThinkingStartElapsed(
      activeThinkingId && hasFinishedItem ? elapsedSecs : 0,
    );
  }
  const currentThinkingSecs = Math.max(0, elapsedSecs - thinkingStartElapsed);

  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const toggleItem = (id: string) => {
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const totalLabel = formatTotalDuration(items);
  const parentSummary = running
    ? `間取りを設計中... ${formatSeconds(elapsedSecs)}`
    : totalLabel
      ? `間取りを設計しました ${totalLabel}`
      : `処理ステップ (${items.length}件)`;

  return (
    <div
      className={`ai-activity-group ${running ? "is-running" : "is-completed"}`}
      role={running ? "status" : undefined}
      aria-live={running ? "polite" : undefined}
    >
      <button
        type="button"
        className="ai-activity-parent"
        aria-expanded={groupExpanded}
        onClick={() => setGroupExpanded((v) => !v)}
      >
        {running && <span className="ai-activity-spinner" aria-hidden="true" />}
        <span className="ai-activity-parent-text">{parentSummary}</span>
        <span className="ai-activity-chevron" aria-hidden="true">
          {groupExpanded ? "⌄" : "›"}
        </span>
      </button>

      {groupExpanded && (
        <div className="ai-activity-list">
          {running && items.length === 0 ? (
            <div className="ai-activity-entry">
              <div className="ai-activity-row is-running">
                <span className="ai-activity-spinner" aria-hidden="true" />
                <span className="ai-activity-summary">
                  Thinking for {formatSeconds(elapsedSecs)}
                </span>
              </div>
            </div>
          ) : (
            items.map((item) => {
              const hasDetail = Boolean(
                item.detail && item.detail.trim().length > 0,
              );
              const isOpen = hasDetail && Boolean(expandedIds[item.id]);
              const isRunning = item.status === "running";
              const isThinkingRunning = item.kind === "thinking" && isRunning;
              const label = isThinkingRunning
                ? `Thinking for ${formatSeconds(currentThinkingSecs)}`
                : item.summary;

              return (
                <div key={item.id} className="ai-activity-entry">
                  {hasDetail ? (
                    <button
                      type="button"
                      className={`ai-activity-row is-clickable status-${item.status}`}
                      aria-expanded={isOpen}
                      onClick={() => toggleItem(item.id)}
                    >
                      {isRunning ? (
                        <span
                          className="ai-activity-spinner"
                          aria-hidden="true"
                        />
                      ) : (
                        <span
                          className="ai-activity-status-icon"
                          aria-hidden="true"
                        >
                          {statusSymbol(item.status)}
                        </span>
                      )}
                      <span className="ai-activity-summary">{label}</span>
                      {item.badge && (
                        <span className="ai-activity-badge">{item.badge}</span>
                      )}
                      <span className="ai-activity-chevron" aria-hidden="true">
                        {isOpen ? "⌄" : "›"}
                      </span>
                    </button>
                  ) : (
                    <div className={`ai-activity-row status-${item.status}`}>
                      {isRunning ? (
                        <span
                          className="ai-activity-spinner"
                          aria-hidden="true"
                        />
                      ) : (
                        <span
                          className="ai-activity-status-icon"
                          aria-hidden="true"
                        >
                          {statusSymbol(item.status)}
                        </span>
                      )}
                      <span className="ai-activity-summary">{label}</span>
                      {item.badge && (
                        <span className="ai-activity-badge">{item.badge}</span>
                      )}
                    </div>
                  )}
                  {isOpen && item.detail && (
                    <pre className="ai-activity-detail">{item.detail}</pre>
                  )}
                </div>
              );
            })
          )}
        </div>
      )}
    </div>
  );
}
