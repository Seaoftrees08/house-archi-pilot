import type { Diagnostic, LifestyleGoalResult } from "../api/types";

interface DiagnosticsPanelProps {
  diagnostics: Diagnostic[];
  explanations?: Record<string, string>;
  lifestyleGoalResults?: LifestyleGoalResult[];
  onSelectDiagnostic: (diag: Diagnostic) => void;
  onRequestAiFix?: (diag: Diagnostic) => void;
}

const GOAL_STATUS_LABELS: Record<LifestyleGoalResult["status"], string> = {
  satisfied: "達成",
  exceeded: "超過",
  unreachable: "未接続",
  not_applicable: "対象外",
};

export function DiagnosticsPanel({
  diagnostics,
  explanations,
  lifestyleGoalResults,
  onSelectDiagnostic,
  onRequestAiFix,
}: DiagnosticsPanelProps) {
  const hasGoals = (lifestyleGoalResults?.length ?? 0) > 0;

  return (
    <div className="diagnostics-panel-container">
      {diagnostics.length === 0 ? (
        <p className="muted-text">
          整合性エラー・法規制警告はありません（0件）。
        </p>
      ) : (
        <ul className="diagnostics-list">
          {diagnostics.map((d, idx) => {
            const explanation = explanations?.[d.rule_id];
            return (
              <li key={`${d.rule_id}-${idx}`} className="diag-row">
                <div className="diag-row-main">
                  <button
                    type="button"
                    className={`diag-item diag-${d.severity}`}
                    onClick={() => onSelectDiagnostic(d)}
                  >
                    <span className="diag-badge">
                      {d.severity === "error" ? "ERR" : "WARN"}
                    </span>
                    <span className="diag-rule">{d.rule_id}</span>
                    <span className="diag-msg">{d.message}</span>
                    {d.location && (
                      <span className="diag-loc">
                        ({d.location.x}, {d.location.y})
                      </span>
                    )}
                  </button>
                  {onRequestAiFix && (
                    <button
                      type="button"
                      className="diag-ai-fix-btn"
                      onClick={() => onRequestAiFix(d)}
                    >
                      AI に修正依頼
                    </button>
                  )}
                </div>
                {explanation && (
                  <p className="diag-explanation">なぜ問題か: {explanation}</p>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {hasGoals && (
        <div
          className="lifestyle-goals-summary"
          data-testid="lifestyle-goals-summary"
        >
          <div className="brief-section-title">生活動線シナリオ達成状況</div>
          <ul className="lifestyle-goals-list">
            {lifestyleGoalResults!.map((g) => (
              <li
                key={g.goal_id}
                className={`lifestyle-goal-status status-${g.status}`}
              >
                <span className="goal-badge">
                  {GOAL_STATUS_LABELS[g.status]}
                </span>
                <span className="goal-name">{g.name}</span>
                <span className="goal-detail">{g.detail}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
