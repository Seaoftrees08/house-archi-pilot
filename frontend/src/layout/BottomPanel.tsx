import type { Diagnostic, ViewModel } from "../api/types";
import { DiagnosticsPanel } from "../panels/DiagnosticsPanel";
import { useUiStore } from "../store/uiStore";

interface BottomPanelProps {
  viewModel: ViewModel;
  onJumpToDiagnostic: (diag: Diagnostic) => void;
  onRequestAiFix?: (diag: Diagnostic) => void;
  onExportDiagnostics?: () => void;
  onCopyDiagnostics?: () => void;
}

export function BottomPanel({
  viewModel,
  onJumpToDiagnostic,
  onRequestAiFix,
  onExportDiagnostics,
  onCopyDiagnostics,
}: BottomPanelProps) {
  const bottomPanelTab = useUiStore((s) => s.bottomPanelTab);
  const setBottomPanelTab = useUiStore((s) => s.setBottomPanelTab);
  const setBottomPanelOpen = useUiStore((s) => s.setBottomPanelOpen);

  const diagCount = viewModel.diagnostics.report.diagnostics.length;
  const trace = viewModel.last_ai_trace;

  return (
    <section className="bottom-panel" aria-label="診断とAIトレース">
      <div className="tab-header" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={bottomPanelTab === "diagnostics"}
          className={`tab-btn ${bottomPanelTab === "diagnostics" ? "active" : ""}`}
          onClick={() => setBottomPanelTab("diagnostics")}
        >
          診断・警告一覧 ({diagCount}件)
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={bottomPanelTab === "ai_trace"}
          className={`tab-btn ${bottomPanelTab === "ai_trace" ? "active" : ""}`}
          onClick={() => setBottomPanelTab("ai_trace")}
        >
          AIトレース
        </button>
        <div className="tab-header-spacer" />
        <button
          type="button"
          className="pane-close-btn"
          title="下部パネルを閉じる"
          aria-label="下部パネルを閉じる"
          onClick={() => setBottomPanelOpen(false)}
        >
          ×
        </button>
      </div>

      <div className="bottom-body">
        {bottomPanelTab === "diagnostics" ? (
          <DiagnosticsPanel
            diagnostics={viewModel.diagnostics.report.diagnostics}
            explanations={viewModel.diagnostics.explanations}
            lifestyleGoalResults={
              viewModel.floorplan.circulation?.lifestyle_goal_results
            }
            onSelectDiagnostic={onJumpToDiagnostic}
            onRequestAiFix={onRequestAiFix}
          />
        ) : (
          <div className="trace-view">
            {(onExportDiagnostics || onCopyDiagnostics) && (
              <div
                className="trace-actions"
                style={{
                  display: "flex",
                  gap: "8px",
                  marginBottom: "8px",
                  alignItems: "center",
                  flexWrap: "wrap",
                }}
              >
                {onExportDiagnostics && (
                  <button
                    type="button"
                    className="ai-header-btn"
                    onClick={onExportDiagnostics}
                    title="秘密情報を自動除外したバグ報告用診断レポート(.json)を保存"
                  >
                    診断ログを保存 (.json)
                  </button>
                )}
                {onCopyDiagnostics && (
                  <button
                    type="button"
                    className="ai-header-btn"
                    onClick={onCopyDiagnostics}
                    title="秘密情報を自動除外した診断レポートJSONをクリップボードへコピー"
                  >
                    診断JSONをコピー
                  </button>
                )}
              </div>
            )}
            {trace ? (
              <>
                <div>
                  <strong>Run:</strong> {trace.run_id} |{" "}
                  <strong>Provider:</strong> {trace.provider_id} (
                  {trace.model_name}) | <strong>Stop:</strong>{" "}
                  {trace.stop_reason} | <strong>Retries:</strong>{" "}
                  {trace.retry_count} | <strong>Latency:</strong>{" "}
                  {trace.latency_ms}ms
                </div>
                <div>
                  <strong>Tokens:</strong> in={trace.token_usage.input_tokens},
                  out={trace.token_usage.output_tokens} |{" "}
                  <strong>Tools:</strong> {trace.tool_calls.join(" -> ")}
                </div>
              </>
            ) : (
              <p className="muted-text">AI実行トレースはまだありません。</p>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
