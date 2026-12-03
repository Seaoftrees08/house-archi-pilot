import type { PatchOp, PendingAiDiffViewModel } from "../api/types";

interface AiDiffPreviewCardProps {
  pending: PendingAiDiffViewModel;
  busy?: boolean;
  onApprove: (
    runId: string,
    idempotencyKey: string,
    expectedBaseRevision: number,
  ) => void;
  onReject: (runId: string) => void;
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
    default:
      return op.op;
  }
}

export function AiDiffPreviewCard({
  pending,
  busy = false,
  onApprove,
  onReject,
}: AiDiffPreviewCardProps) {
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
          disabled={busy}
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
          disabled={busy}
          onClick={() => onReject(pending.run_id)}
        >
          却下
        </button>
      </div>
    </div>
  );
}
