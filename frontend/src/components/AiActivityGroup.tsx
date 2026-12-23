import { useState } from "react";
import type { AiActivityItem } from "../api/types";

interface AiActivityGroupProps {
  items: AiActivityItem[];
  running?: boolean;
  elapsedSecs?: number;
  defaultExpanded?: boolean;
}

function formatTotalDuration(items: AiActivityItem[]): string | null {
  const totalMs = items.reduce((acc, item) => acc + (item.duration_ms ?? 0), 0);
  if (totalMs <= 0) return null;
  const secs = Math.floor(totalMs / 1000);
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${m}m ${rem}s`;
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
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const toggleItem = (id: string) => {
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const totalLabel = formatTotalDuration(items);
  const parentSummary = running
    ? `間取りを設計中... ${elapsedSecs}s`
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
                  Thinking for {elapsedSecs}s
                </span>
              </div>
            </div>
          ) : (
            items.map((item) => {
              const hasDetail = Boolean(item.detail && item.detail.trim().length > 0);
              const isOpen = hasDetail && Boolean(expandedIds[item.id]);
              const isThinkingRunning =
                item.kind === "thinking" && item.status === "running";
              const label = isThinkingRunning
                ? `Thinking for ${elapsedSecs}s`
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
                      {isThinkingRunning ? (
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
                      {isThinkingRunning ? (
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
