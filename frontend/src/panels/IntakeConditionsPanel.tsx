import { useEffect, useState } from "react";
import type {
  IntakeAnswer,
  IntakeAnswerStatus,
  ProjectIntake,
  RequirementPolarity,
  RequirementPriority,
  ViewModel,
} from "../api/types";

const BASIC_QUESTIONS: Array<{ id: string; title: string; hint: string }> = [
  { id: "B1", title: "どんな一日を実現したいか・今の不満", hint: "朝・帰宅・休日の場面、残したい良さ" },
  { id: "B2", title: "今と将来、誰が何人でどう暮らすか", hint: "人数・在宅・来客・将来の変化（氏名不要）" },
  { id: "B3", title: "土地は決まっているか・方位と接道", hint: "実敷地/仮敷地、境界寸法・道路辺・眺望" },
  { id: "B4", title: "車・自転車・庭など空けたい範囲", hint: "台数・並列/縦列・玄関までの経路" },
  { id: "B5", title: "予算と広さの余地", hint: "延床の目標と上限、階数、工法（金額原文はAI非送信）" },
  { id: "B6", title: "欲しい部屋と最低限置きたい物", hint: "用途・階・面積・兼用可否・同名室は別ID管理" },
  { id: "B7", title: "誰がどこを通り何を運ぶか", hint: "帰宅・買物・洗濯・来客・夜間の動線" },
  { id: "B8", title: "明るさ・温熱・視線・音の条件", hint: "季節・時間帯・窓の向き・隣家との関係" },
];

const DETAIL_CHECKLIST: Array<{ id: string; label: string }> = [
  { id: "D1", label: "土地あり（周辺建物・眺望・騒音・高低差）" },
  { id: "D2", label: "来客・複数人の朝支度（洗面と脱衣分離・トイレ数）" },
  { id: "D3", label: "家事・収納（食品庫・洗濯完結・季節物）" },
  { id: "D4", label: "在宅・子育て・将来同居（音・見守り・1F完結）" },
  { id: "D5", label: "吹抜・大空間・多層（階段・上下階の重なり）" },
  { id: "D6", label: "日中の作業・夜間利用（眩しさ・照明）" },
  { id: "D7", label: "暑さ・寒さ（西日・庇・通風・断熱希望）" },
  { id: "D8", label: "意匠・費用が競合（残す特徴・代替手段）" },
];

interface IntakeConditionsPanelProps {
  viewModel: ViewModel;
  onSaveDraft?: (draft: ProjectIntake) => void;
  onResumeDraft?: () => void;
  onDiscardDraft?: () => void;
  onApproveRequirements?: (
    expectedBaseRevision: number,
    intake: ProjectIntake,
  ) => void;
}

function emptyIntake(base?: ProjectIntake | null): ProjectIntake {
  if (base) return base;
  return {
    requirements_version: 0,
    site_mode: "real",
    answers: [],
    requirements: [],
    assumptions: [],
    open_items: [],
  };
}

export function IntakeConditionsPanel({
  viewModel,
  onSaveDraft,
  onResumeDraft,
  onDiscardDraft,
  onApproveRequirements,
}: IntakeConditionsPanelProps) {
  const [draft, setDraft] = useState<ProjectIntake>(() =>
    emptyIntake(viewModel.intake_draft ?? viewModel.intake),
  );
  const [stepIdx, setStepIdx] = useState(0);
  const [showDetails, setShowDetails] = useState(false);
  const [showConfirmSummary, setShowConfirmSummary] = useState(false);

  // #8: Resume/Discard/別プロジェクト読込時の viewModel 変化をフォームへ同期
  useEffect(() => {
    setDraft(emptyIntake(viewModel.intake_draft ?? viewModel.intake));
  }, [
    viewModel.properties.project_name,
    viewModel.intake_draft,
    viewModel.intake,
  ]);

  const currentQ = BASIC_QUESTIONS[stepIdx];
  const existingAnswer = draft.answers.find((a) => a.question_id === currentQ.id);

  const upsertAnswer = (
    questionId: string,
    patch: Partial<IntakeAnswer>,
    instanceId?: string,
  ) => {
    setDraft((prev) => {
      const idx = prev.answers.findIndex(
        (a) =>
          a.question_id === questionId &&
          (a.instance_id ?? null) === (instanceId ?? null),
      );
      const nextAns: IntakeAnswer =
        idx >= 0
          ? { ...prev.answers[idx], ...patch }
          : {
              answer_id: `ans-${questionId}-${instanceId ?? "main"}`,
              question_id: questionId,
              instance_id: instanceId ?? null,
              status: "answered",
              priority: "prefer",
              polarity: "affirm",
              value: { kind: "none" },
              free_text: "",
              source: "client",
              confirmed: false,
              ...patch,
            };
      const answers = [...prev.answers];
      if (idx >= 0) answers[idx] = nextAns;
      else answers.push(nextAns);
      return { ...prev, answers };
    });
  };

  const addChildRoomInstance = () => {
    const uid = `room-${Date.now()}-${draft.answers.length + 1}`;
    upsertAnswer(
      "B6",
      {
        answer_id: `ans-B6-${uid}`,
        status: "answered",
        priority: "must",
        polarity: "affirm",
        value: {
          kind: "room_request",
          value: {
            target_room_id: uid,
            room_kind: "bedroom",
            name: "子供室",
            floor_index: 2,
            sharable: false,
          },
        },
        free_text: "",
      },
      uid,
    );
  };

  return (
    <section
      className="intake-conditions-panel"
      data-testid="intake-conditions-panel"
    >
      <div className="brief-section-header">
        <h4>家づくりの条件（事前票 B1〜B8）</h4>
        <span className="intake-site-badge">
          {draft.site_mode === "provisional" ? "仮敷地" : "実敷地"}
          {" / "}条件版 v{viewModel.intake?.requirements_version ?? 0}
        </span>
      </div>

      {viewModel.intake_draft_revision_diverged && (
        <div className="intake-warning" role="alert">
          下書き保存後に図面版が更新されています。差分を確認してから続けてください。
        </div>
      )}

      <div className="intake-step-nav">
        {BASIC_QUESTIONS.map((q, i) => (
          <button
            key={q.id}
            type="button"
            className={i === stepIdx ? "active" : ""}
            onClick={() => setStepIdx(i)}
          >
            {q.id}
          </button>
        ))}
      </div>

      <div className="intake-question-card">
        <strong>
          {currentQ.id}: {currentQ.title}
        </strong>
        <p className="intake-hint">{currentQ.hint}</p>

        <div className="intake-status-row">
          {(
            [
              ["answered", "回答"],
              ["undecided", "未定"],
              ["request_proposal", "提案してほしい"],
              ["not_applicable", "該当なし"],
            ] as Array<[IntakeAnswerStatus, string]>
          ).map(([status, label]) => (
            <button
              key={status}
              type="button"
              className={
                (existingAnswer?.status ?? "unanswered") === status
                  ? "selected"
                  : ""
              }
              onClick={() => upsertAnswer(currentQ.id, { status })}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="intake-priority-row">
          <select
            aria-label="優先度"
            value={existingAnswer?.priority ?? "prefer"}
            onChange={(e) =>
              upsertAnswer(currentQ.id, {
                priority: e.target.value as RequirementPriority,
              })
            }
          >
            <option value="must">必須</option>
            <option value="prefer">希望</option>
          </select>
          <select
            aria-label="肯定・回避"
            value={existingAnswer?.polarity ?? "affirm"}
            onChange={(e) =>
              upsertAnswer(currentQ.id, {
                polarity: e.target.value as RequirementPolarity,
              })
            }
          >
            <option value="affirm">求める</option>
            <option value="avoid">避ける</option>
          </select>
        </div>

        <textarea
          aria-label={`${currentQ.id} 自由記述`}
          rows={3}
          value={existingAnswer?.free_text ?? ""}
          onChange={(e) =>
            upsertAnswer(currentQ.id, {
              free_text: e.target.value,
              status: existingAnswer?.status ?? "answered",
            })
          }
          placeholder="自由記述（未定でも保存して中断できます）"
        />

        {currentQ.id === "B6" && (
          <div className="intake-room-repeat">
            <button type="button" onClick={addChildRoomInstance}>
              ＋ 同名でも別IDで部屋を追加（例: 子供室）
            </button>
            <small>
              登録室数:{" "}
              {
                draft.answers.filter(
                  (a) => a.question_id === "B6" && a.value.kind === "room_request",
                ).length
              }
            </small>
          </div>
        )}
      </div>

      <button type="button" onClick={() => setShowDetails((v) => !v)}>
        {showDetails ? "詳細チェックリストを閉じる" : "任意の詳細チェックリストを開く"}
      </button>
      {showDetails && (
        <ul className="intake-detail-checklist">
          {DETAIL_CHECKLIST.map((item) => (
            <li key={item.id}>
              <label>
                <input
                  type="checkbox"
                  checked={draft.answers.some(
                    (a) => a.question_id === item.id && a.status === "answered",
                  )}
                  onChange={(e) =>
                    upsertAnswer(item.id, {
                      status: e.target.checked ? "answered" : "not_applicable",
                    })
                  }
                />
                {item.label}
              </label>
            </li>
          ))}
        </ul>
      )}

      {viewModel.outbound_ai_preview && (
        <div className="intake-outbound-preview">
          <small>
            AI送信除外: {viewModel.outbound_ai_preview.excluded_fields.join(" / ")}
          </small>
        </div>
      )}

      <div className="intake-actions">
        <button type="button" onClick={() => onSaveDraft?.(draft)}>
          保存して中断
        </button>
        <button type="button" onClick={() => onResumeDraft?.()}>
          下書きを再開
        </button>
        <button type="button" onClick={() => onDiscardDraft?.()}>
          下書きを破棄
        </button>
        <button
          type="button"
          onClick={() => setShowConfirmSummary((v) => !v)}
        >
          {showConfirmSummary ? "確認表を閉じる" : "条件の確認・承認"}
        </button>
      </div>

      {showConfirmSummary && (
        <div
          className="intake-confirm-summary"
          data-testid="intake-confirm-summary"
        >
          <h5>生成条件の確認（{draft.site_mode === "provisional" ? "仮敷地" : "実敷地"}）</h5>
          <ul>
            <li>
              <strong>必ず守る:</strong>{" "}
              {draft.answers.filter(
                (a) => a.priority === "must" && a.polarity !== "avoid",
              ).length}件
            </li>
            <li>
              <strong>できれば:</strong>{" "}
              {draft.answers.filter(
                (a) => a.priority === "prefer" && a.polarity !== "avoid",
              ).length}件
            </li>
            <li>
              <strong>避ける:</strong>{" "}
              {draft.answers.filter((a) => a.polarity === "avoid").length}件
            </li>
            <li>
              <strong>今回の仮定:</strong> {draft.assumptions.length}件
            </li>
            <li>
              <strong>設計士に確認:</strong>{" "}
              {draft.open_items.filter((i) => i.owner === "architect").length}件
            </li>
          </ul>
          <button
            type="button"
            disabled={!onApproveRequirements}
            onClick={() =>
              onApproveRequirements?.(viewModel.properties.revision, draft)
            }
          >
            要件を一括承認（図面承認とは別操作）
          </button>
        </div>
      )}
    </section>
  );
}
