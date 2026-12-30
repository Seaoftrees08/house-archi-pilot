import {
  DESIGN_PRINCIPLE_LABELS,
  type DesignBrief,
  type PatchOp,
  type PendingAiDiffViewModel,
} from "../api/types";

const REJECT_REASON_CHIPS = [
  "部屋が狭い",
  "動線が悪い",
  "要望と違う",
  "収納が足りない",
];

interface AiDiffPreviewCardProps {
  pending: PendingAiDiffViewModel;
  currentDesignBrief?: DesignBrief | null;
  busy?: boolean;
  reviewBusy?: boolean;
  canRequestReview?: boolean;
  diffPreviewMode?: "after" | "before";
  onChangeDiffPreviewMode?: (mode: "after" | "before") => void;
  onApprove: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onReject: (runId: string, reason?: string) => void;
  onRequestReview?: () => void;
}

function summarizePatchOp(op: PatchOp): string {
  switch (op.op) {
    case "add_room":
      return `部屋追加: ${op.room.name}`;
    case "update_room":
      return `部屋更新: ${op.room.name}`;
    case "remove_room":
      return `部屋削除: ${op.room_id}`;
    case "add_wall":
      return `壁追加 (${op.wall.start.x},${op.wall.start.y})→(${op.wall.end.x},${op.wall.end.y})`;
    case "update_wall":
      return `壁更新: ${op.wall.id}`;
    case "remove_wall":
      return `壁削除: ${op.wall_id}`;
    case "add_opening":
      return `建具追加 (${op.opening.kind})`;
    case "add_column":
      return `柱追加 (${op.column.position.x},${op.column.position.y})`;
    case "update_design_brief":
      return "設計方針（DesignBrief）更新";
    default:
      return op.op;
  }
}

export function AiDiffPreviewCard({
  pending,
  currentDesignBrief = null,
  busy = false,
  reviewBusy = false,
  canRequestReview = false,
  diffPreviewMode = "after",
  onChangeDiffPreviewMode,
  onApprove,
  onReject,
  onRequestReview,
}: AiDiffPreviewCardProps) {
  const isBriefOnly =
    pending.operations.length > 0 &&
    pending.operations.every((op) => op.op === "update_design_brief");

  if (isBriefOnly) {
    const first = pending.operations[0];
    const proposed = first.op === "update_design_brief" ? first.brief : null;
    const beforeMust = currentDesignBrief?.must_haves ?? [];
    const afterMust = proposed?.must_haves ?? [];
    const addedMust = afterMust.filter((x) => !beforeMust.includes(x));
    const removedMust = beforeMust.filter((x) => !afterMust.includes(x));
    const beforeAvoid = currentDesignBrief?.avoid_list ?? [];
    const afterAvoid = proposed?.avoid_list ?? [];
    const addedAvoid = afterAvoid.filter((x) => !beforeAvoid.includes(x));
    const removedAvoid = beforeAvoid.filter((x) => !afterAvoid.includes(x));
    const beforeTradeoff = currentDesignBrief?.tradeoff_summary ?? "";
    const afterTradeoff = proposed?.tradeoff_summary ?? "";

    return (
      <div className="diff-card diff-card-brief" data-testid="ai-diff-preview-card">
        <div className="diff-card-header">
          <strong>設計方針の更新提案 (rev.{pending.base_revision}基準)</strong>
        </div>
        <p className="diff-rationale">{pending.rationale}</p>
        {proposed ? (
          <div className="diff-brief-compare">
            <div className="diff-brief-row">
              <span className="diff-brief-label">優先順位:</span>
              <div>
                <div className="diff-brief-before">
                  変更前:{" "}
                  {currentDesignBrief
                    ? currentDesignBrief.priority_ranking
                        .map((a, i) => `${i + 1}.${DESIGN_PRINCIPLE_LABELS[a]}`)
                        .join(" > ")
                    : "未設定"}
                </div>
                <div className="diff-brief-after">
                  変更後:{" "}
                  {proposed.priority_ranking
                    .map((a, i) => `${i + 1}.${DESIGN_PRINCIPLE_LABELS[a]}`)
                    .join(" > ")}
                </div>
              </div>
            </div>
            {(beforeMust.length > 0 || afterMust.length > 0) && (
              <div className="diff-brief-row">
                <span className="diff-brief-label">必須要望:</span>
                <div>
                  <div className="diff-brief-before">
                    変更前: {beforeMust.join("、") || "なし"}
                  </div>
                  <div className="diff-brief-after">
                    変更後: {afterMust.join("、") || "なし"}
                    {addedMust.length > 0 && ` (+${addedMust.join("、")})`}
                    {removedMust.length > 0 && ` (-${removedMust.join("、")})`}
                  </div>
                </div>
              </div>
            )}
            {(beforeAvoid.length > 0 || afterAvoid.length > 0) && (
              <div className="diff-brief-row">
                <span className="diff-brief-label">回避事項:</span>
                <div>
                  <div className="diff-brief-before">
                    変更前: {beforeAvoid.join("、") || "なし"}
                  </div>
                  <div className="diff-brief-after">
                    変更後: {afterAvoid.join("、") || "なし"}
                    {addedAvoid.length > 0 && ` (+${addedAvoid.join("、")})`}
                    {removedAvoid.length > 0 && ` (-${removedAvoid.join("、")})`}
                  </div>
                </div>
              </div>
            )}
            {(beforeTradeoff || afterTradeoff) && (
              <div className="diff-brief-row">
                <span className="diff-brief-label">判断基準:</span>
                <div>
                  <div className="diff-brief-before">
                    変更前: {beforeTradeoff || "なし"}
                  </div>
                  <div className="diff-brief-after">
                    変更後: {afterTradeoff || "なし"}
                  </div>
                </div>
              </div>
            )}
          </div>
        ) : (
          <p className="diff-brief-before">設計方針をクリアします。</p>
        )}
        <div className="diff-actions">
          <button
            type="button"
            className="btn-primary"
            disabled={busy || reviewBusy}
            onClick={() =>
              onApprove(
                pending.run_id,
                pending.idempotency_key,
                pending.base_revision,
              )
            }
          >
            {busy ? "適用中..." : "承認して適用"}
          </button>
          <button
            type="button"
            className="btn-secondary"
            disabled={busy || reviewBusy}
            onClick={() => onReject(pending.run_id)}
          >
            却下
          </button>
        </div>
      </div>
    );
  }

  const summary = pending.summary ?? null;
  const scoreDelta =
    summary && summary.score_before !== null && summary.score_after !== null
      ? summary.score_after - summary.score_before
      : null;

  return (
    <div className="diff-card" data-testid="ai-diff-preview-card">
      <div className="diff-card-header">
        <strong>AI提案の承認待ち (rev.{pending.base_revision}基準)</strong>
        {onChangeDiffPreviewMode && (
          <div className="diff-mode-toggle" role="group" aria-label="差分表示切替">
            <button
              type="button"
              className={diffPreviewMode === "before" ? "active" : ""}
              aria-pressed={diffPreviewMode === "before"}
              onClick={() => onChangeDiffPreviewMode("before")}
            >
              変更前
            </button>
            <button
              type="button"
              className={diffPreviewMode === "after" ? "active" : ""}
              aria-pressed={diffPreviewMode === "after"}
              onClick={() => onChangeDiffPreviewMode("after")}
            >
              変更後
            </button>
          </div>
        )}
      </div>
      <p className="diff-rationale">{pending.rationale}</p>

      {summary && (
        <div className="diff-summary-box" data-testid="diff-summary-box">
          <div className="diff-summary-metrics">
            <span>
              延床: {summary.total_tsubo_before.toFixed(1)}坪 →{" "}
              <strong>{summary.total_tsubo_after.toFixed(1)}坪</strong>
            </span>
            {summary.score_before !== null && summary.score_after !== null && (
              <span>
                スコア: {summary.score_before} →{" "}
                <strong>{summary.score_after}点</strong>
                {scoreDelta !== null && (
                  <> ({scoreDelta >= 0 ? `+${scoreDelta}` : scoreDelta})</>
                )}
              </span>
            )}
            <span>
              診断: 解消{summary.resolved_diagnostics_count} / 新規
              {summary.new_diagnostics_count}
            </span>
          </div>

          {summary.room_area_changes.length > 0 && (
            <ul className="diff-room-changes">
              {summary.room_area_changes.map((c, idx) => (
                <li key={`${c.floor_name}-${c.room_name}-${idx}`}>
                  {c.floor_name} {c.room_name}:{" "}
                  {c.before_tatami === null
                    ? `新規 (${c.after_tatami?.toFixed(1)}畳)`
                    : c.after_tatami === null
                      ? `削除 (${c.before_tatami.toFixed(1)}畳)`
                      : `${c.before_tatami.toFixed(1)}畳 → ${c.after_tatami.toFixed(1)}畳 (${c.delta_tatami >= 0 ? "+" : ""}${c.delta_tatami.toFixed(1)}畳)`}
                </li>
              ))}
            </ul>
          )}

          {summary.must_have_checks.length > 0 && (
            <div className="diff-must-haves">
              <strong>必須要望チェック:</strong>
              <ul>
                {summary.must_have_checks.map((item, idx) => {
                  const icon = !item.verified_by_rust
                    ? "?"
                    : item.satisfied
                      ? "✓"
                      : "✗";
                  const tone = !item.verified_by_rust
                    ? "check-ai"
                    : item.satisfied
                      ? "check-ok"
                      : "check-missing";
                  return (
                    <li key={`${item.requirement}-${idx}`} className={tone}>
                      <span className="must-have-icon" aria-hidden="true">
                        {icon}
                      </span>{" "}
                      <span>{item.requirement}</span>{" "}
                      <span className="muted-text">
                        ({item.verified_by_rust ? "Rust確証" : "AI未検証"}:{" "}
                        {item.evidence})
                      </span>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </div>
      )}

      {pending.operations.length > 0 && (
        <details className="diff-ops-details" open={!summary}>
          <summary>操作詳細 ({pending.operations.length}件)</summary>
          <ul className="diff-op-list">
            {pending.operations.map((op, idx) => (
              <li key={`${pending.run_id}-${idx}`}>{summarizePatchOp(op)}</li>
            ))}
          </ul>
        </details>
      )}

      {pending.preview_only && (
        <div className="diff-preview-only-banner" role="alert">
          閲覧専用（必須条件未達のため適用不可）：再修正または条件の再承認へ進んでください。
        </div>
      )}

      {pending.evaluation_report && (
        <div className="diff-evaluation-summary" data-testid="diff-evaluation-summary">
          <strong>{pending.evaluation_report.summary_line}</strong>
          <ul>
            {pending.evaluation_report.categories.map((cat) => (
              <li key={cat.category}>
                {cat.label_ja}: 達成{cat.satisfied_count} / 未達{cat.unsatisfied_count} / 未判定
                {cat.undetermined_count}
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="diff-actions">
        <button
          type="button"
          className="btn-primary"
          disabled={busy || reviewBusy || Boolean(pending.preview_only)}
          onClick={() =>
            onApprove(
              pending.run_id,
              pending.idempotency_key,
              pending.base_revision,
            )
          }
        >
          {busy ? "適用中..." : pending.preview_only ? "閲覧専用（適用不可）" : "承認して適用"}
        </button>
        {onRequestReview && (
          <button
            type="button"
            className="btn-secondary diff-review-btn"
            disabled={busy || reviewBusy || !canRequestReview}
            title={
              canRequestReview
                ? "レビュー用モデルを選んで客観レビューを依頼します"
                : "設定画面で AI モデルを登録してください"
            }
            onClick={onRequestReview}
          >
            {reviewBusy ? "レビュー中..." : "別 AI にレビューさせる"}
          </button>
        )}
        <button
          type="button"
          className="btn-secondary"
          disabled={busy || reviewBusy}
          onClick={() => onReject(pending.run_id)}
        >
          却下
        </button>
      </div>

      <div className="diff-reject-chips" aria-label="却下理由ショートカット">
        <span className="muted-text">理由付きで却下:</span>
        {REJECT_REASON_CHIPS.map((chip) => (
          <button
            key={chip}
            type="button"
            className="reject-chip-btn"
            disabled={busy || reviewBusy}
            onClick={() => onReject(pending.run_id, chip)}
          >
            {chip}
          </button>
        ))}
      </div>
    </div>
  );
}
