import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { ProviderProfile } from "../api/types";

interface ReviewModelPickerModalProps {
  open: boolean;
  profiles: ProviderProfile[];
  designerProfileId?: string | null;
  defaultReviewerProfileId?: string | null;
  onCancel: () => void;
  onConfirm: (reviewerProfileId: string, saveAsDefault: boolean) => void;
}

function pickInitialReviewerId(
  profiles: ProviderProfile[],
  designerProfileId?: string | null,
  defaultReviewerProfileId?: string | null,
): string {
  if (profiles.length === 0) return "";
  if (
    defaultReviewerProfileId &&
    defaultReviewerProfileId !== designerProfileId &&
    profiles.some((p) => p.id === defaultReviewerProfileId)
  ) {
    return defaultReviewerProfileId;
  }
  const nonDesigner = profiles.find((p) => p.id !== designerProfileId);
  if (nonDesigner) return nonDesigner.id;
  if (
    defaultReviewerProfileId &&
    profiles.some((p) => p.id === defaultReviewerProfileId)
  ) {
    return defaultReviewerProfileId;
  }
  return profiles[0].id;
}

export function ReviewModelPickerModal({
  open,
  profiles,
  designerProfileId = null,
  defaultReviewerProfileId = null,
  onCancel,
  onConfirm,
}: ReviewModelPickerModalProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const titleId = useId();
  const radioName = useId();

  const initialId = useMemo(
    () =>
      pickInitialReviewerId(
        profiles,
        designerProfileId,
        defaultReviewerProfileId,
      ),
    [profiles, designerProfileId, defaultReviewerProfileId],
  );
  const [selectedId, setSelectedId] = useState(initialId);
  const [saveAsDefault, setSaveAsDefault] = useState(false);

  useEffect(() => {
    if (open) {
      setSelectedId(initialId);
      setSaveAsDefault(false);
    }
  }, [open, initialId]);

  useEffect(() => {
    const dlg = dialogRef.current;
    if (!dlg) return;
    if (open) {
      if (!dlg.open) {
        if (typeof dlg.showModal === "function") {
          dlg.showModal();
        } else {
          dlg.setAttribute("open", "");
        }
      }
    } else if (dlg.open) {
      if (typeof dlg.close === "function") {
        dlg.close();
      } else {
        dlg.removeAttribute("open");
      }
    }
  }, [open]);

  if (!open) {
    return <dialog ref={dialogRef} className="modal-dialog" />;
  }

  return (
    <dialog
      ref={dialogRef}
      className="modal-dialog review-picker-dialog"
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        onCancel();
      }}
    >
      <div className="modal-header">
        <h1 id={titleId}>どのモデルでレビューしますか？</h1>
        <button type="button" onClick={onCancel}>
          閉じる
        </button>
      </div>
      <div className="modal-body">
        <p className="muted-text">
          設計案を作成したモデルとは別のモデルを選ぶと、より客観的な指摘が得られます。
        </p>
        <div className="review-picker-list" role="radiogroup" aria-labelledby={titleId}>
          {profiles.map((p) => {
            const isDesigner = Boolean(
              designerProfileId && p.id === designerProfileId,
            );
            const checked = selectedId === p.id;
            return (
              <label
                key={p.id}
                className={`review-picker-option ${checked ? "selected" : ""}`}
              >
                <input
                  type="radio"
                  name={radioName}
                  value={p.id}
                  checked={checked}
                  onChange={() => setSelectedId(p.id)}
                />
                <span className="review-picker-info">
                  <strong>{p.display_name}</strong>
                  <span className="muted-text"> ({p.model_name})</span>
                </span>
                {isDesigner && (
                  <span className="badge-origin-model">作成元モデル</span>
                )}
              </label>
            );
          })}
        </div>
        <label className="palette-checkbox review-picker-default-check">
          <input
            type="checkbox"
            checked={saveAsDefault}
            onChange={(e) => setSaveAsDefault(e.target.checked)}
          />
          このモデルを次回レビューの既定候補にする
        </label>
      </div>
      <div className="modal-footer">
        <button type="button" className="btn-secondary" onClick={onCancel}>
          キャンセル
        </button>
        <button
          type="button"
          className="btn-primary"
          disabled={!selectedId}
          onClick={() => onConfirm(selectedId, saveAsDefault)}
        >
          このモデルでレビュー開始
        </button>
      </div>
    </dialog>
  );
}
