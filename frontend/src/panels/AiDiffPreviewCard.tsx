import {
  DESIGN_PRINCIPLE_LABELS,
  type DesignBrief,
  type PatchOp,
  type PendingAiDiffViewModel,
} from "../api/types";

interface AiDiffPreviewCardProps {
  pending: PendingAiDiffViewModel;
  currentDesignBrief?: DesignBrief | null;
  busy?: boolean;
  reviewBusy?: boolean;
  canRequestReview?: boolean;
  onApprove: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onReject: (runId: string) => void;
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

  return (
    <div className="diff-card" data-testid="ai-diff-preview-card">
      <div className="diff-card-header">
        <strong>AI提案の承認待ち (rev.{pending.base_revision}基準)</strong>
      </div>
      <p className="diff-rationale">{pending.rationale}</p>
      <ul className="diff-op-list">
        {pending.operations.map((op, idx) => (
          <li key={`${pending.run_id}-${idx}`}>{summarizePatchOp(op)}</li>
        ))}
      </ul>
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
        {onRequestReview && (
          <button
            type="button"
            className="btn-secondary diff-review-btn"
            disabled={busy || reviewBusy || !canRequestReview}
            title={
              canRequestReview
                ? "別AIに客観レビューを依頼して改善を検討します"
                : "BYOK設定でレビューAIプロファイルを選択してください"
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
    </div>
  );
}
