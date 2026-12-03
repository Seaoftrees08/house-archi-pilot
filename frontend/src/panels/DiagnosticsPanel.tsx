import type { Diagnostic } from "../api/types";

interface DiagnosticsPanelProps {
  diagnostics: Diagnostic[];
  onSelectDiagnostic: (diag: Diagnostic) => void;
}

export function DiagnosticsPanel({
  diagnostics,
  onSelectDiagnostic,
}: DiagnosticsPanelProps) {
  if (diagnostics.length === 0) {
    return (
      <p className="muted-text">
        整合性エラー・法規制警告はありません（0件）。
      </p>
    );
  }

  return (
    <ul className="diagnostics-list">
      {diagnostics.map((d, idx) => (
        <li key={`${d.rule_id}-${idx}`}>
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
        </li>
      ))}
    </ul>
  );
}
