import { useEffect, useState } from "react";
import { IntakeConditionsPanel } from "./IntakeConditionsPanel";
import {
  ALL_DESIGN_PRINCIPLE_AXES,
  DESIGN_PRINCIPLE_LABELS,
  type CirculationGoalPriority,
  type CirculationPreferences,
  type CirculationTemplateId,
  type DesignBrief,
  type DesignPrincipleAxis,
  type PatchBatch,
  type UiCommand,
  type ViewModel,
} from "../api/types";

const CIRCULATION_TEMPLATES: {
  id: CirculationTemplateId;
  label: string;
  defaultHops: number;
  rationale: string;
}[] = [
  {
    id: "return_handwash",
    label: "帰宅ただいま手洗い",
    defaultHops: 1,
    rationale: "玄関から洗面所へ直行できる動線",
  },
  {
    id: "toilet_to_washroom",
    label: "トイレ→洗面所",
    defaultHops: 1,
    rationale: "トイレ後にすぐ手洗いできる動線",
  },
  {
    id: "grocery_to_pantry",
    label: "買物搬入→パントリー/キッチン",
    defaultHops: 1,
    rationale: "玄関・勝手口から収納/キッチンへ短距離搬入",
  },
  {
    id: "laundry_flow",
    label: "洗濯完結動線",
    defaultHops: 1,
    rationale: "洗面脱衣から物干し/収納へ短距離移動",
  },
  {
    id: "guest_separation",
    label: "来客分離",
    defaultHops: 2,
    rationale: "玄関からLDK・トイレへ寝室を経由しない",
  },
  {
    id: "one_floor_aging",
    label: "老後1F完結",
    defaultHops: 2,
    rationale: "1F主寝室から水回り・LDKへ1F内で完結",
  },
];

function effectiveCirculation(
  prefs: CirculationPreferences | undefined,
): CirculationPreferences {
  return (
    prefs ?? {
      allow_separate_bath_and_washroom: false,
      strict_toilet_isolation: false,
      lifestyle_goals: [],
    }
  );
}

interface DesignBriefPanelProps {
  viewModel: ViewModel;
  onApplyHumanPatch: (batch: PatchBatch) => void;
  onDispatchCommand?: (command: UiCommand) => void;
}

const MAX_MUST_HAVES = 20;
const MAX_AVOIDS = 12;
const MAX_ITEM_CHARS = 80;
const MAX_TRADEOFF_CHARS = 240;

const ONESHOT_PRESETS: {
  label: string;
  ranking: DesignPrincipleAxis[];
}[] = [
  {
    label: "コスパ・合理性重視",
    ranking: [
      "structure_cost",
      "storage_first",
      "daily_circulation",
      "zoning_acoustics",
      "passive_site",
      "spatial_comfort",
      "future_flexibility",
    ],
  },
  {
    label: "家事ラク回遊重視",
    ranking: [
      "daily_circulation",
      "storage_first",
      "zoning_acoustics",
      "structure_cost",
      "passive_site",
      "spatial_comfort",
      "future_flexibility",
    ],
  },
  {
    label: "日射・パッシブ重視",
    ranking: [
      "passive_site",
      "spatial_comfort",
      "zoning_acoustics",
      "daily_circulation",
      "structure_cost",
      "storage_first",
      "future_flexibility",
    ],
  },
  {
    label: "将来 1F 完結重視",
    ranking: [
      "future_flexibility",
      "zoning_acoustics",
      "daily_circulation",
      "storage_first",
      "passive_site",
      "structure_cost",
      "spatial_comfort",
    ],
  },
];

function effectiveBrief(brief: DesignBrief | null | undefined): DesignBrief {
  if (brief && brief.priority_ranking.length === 7) {
    return brief;
  }
  return {
    priority_ranking: [...ALL_DESIGN_PRINCIPLE_AXES],
    must_haves: brief?.must_haves ?? [],
    avoid_list: brief?.avoid_list ?? [],
    tradeoff_summary: brief?.tradeoff_summary ?? "",
  };
}

export function DesignBriefPanel({
  viewModel,
  onApplyHumanPatch,
  onDispatchCommand,
}: DesignBriefPanelProps) {
  const brief = effectiveBrief(viewModel.design_brief);
  const circ = effectiveCirculation(
    viewModel.properties.circulation_preferences,
  );
  const score = viewModel.quality_score ?? null;

  const commitCirculation = (
    next: CirculationPreferences,
    description: string,
  ) => {
    onApplyHumanPatch({
      idempotency_key: crypto.randomUUID(),
      source: "human",
      description,
      operations: [
        { op: "update_circulation_preferences", preferences: next },
      ],
    });
  };

  const [mustInput, setMustInput] = useState("");
  const [avoidInput, setAvoidInput] = useState("");
  const [tradeoffDraft, setTradeoffDraft] = useState<string | null>(null);

  useEffect(() => {
    setTradeoffDraft(null);
  }, [brief.tradeoff_summary]);

  useEffect(() => {
    setMustInput("");
    setAvoidInput("");
    setTradeoffDraft(null);
  }, [viewModel.properties.project_name]);

  const commitBrief = (next: DesignBrief, description: string) => {
    onApplyHumanPatch({
      idempotency_key: crypto.randomUUID(),
      source: "human",
      description,
      operations: [{ op: "update_design_brief", brief: next }],
    });
  };

  const handleMoveAxis = (index: number, delta: -1 | 1) => {
    const target = index + delta;
    if (target < 0 || target >= brief.priority_ranking.length) return;
    const nextRanking = [...brief.priority_ranking];
    const tmp = nextRanking[index];
    nextRanking[index] = nextRanking[target];
    nextRanking[target] = tmp;
    commitBrief(
      { ...brief, priority_ranking: nextRanking },
      `設計方針の優先順位を変更 (${DESIGN_PRINCIPLE_LABELS[tmp]})`,
    );
  };

  const handleAddTag = (field: "must_haves" | "avoid_list", raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    const existing = brief[field];
    const limit = field === "must_haves" ? MAX_MUST_HAVES : MAX_AVOIDS;
    if (existing.length >= limit) return;
    const clipped = Array.from(trimmed).slice(0, MAX_ITEM_CHARS).join("");
    if (existing.includes(clipped)) return;
    commitBrief(
      { ...brief, [field]: [...existing, clipped] },
      field === "must_haves" ? `必須要望を追加: ${clipped}` : `回避事項を追加: ${clipped}`,
    );
    if (field === "must_haves") setMustInput("");
    else setAvoidInput("");
  };

  const handleRemoveTag = (field: "must_haves" | "avoid_list", idx: number) => {
    const nextList = brief[field].filter((_, i) => i !== idx);
    commitBrief(
      { ...brief, [field]: nextList },
      field === "must_haves" ? "必須要望を削除" : "回避事項を削除",
    );
  };

  const currentTradeoff = tradeoffDraft ?? brief.tradeoff_summary;

  return (
    <div className="design-brief-panel" data-testid="design-brief-panel">
      {score && (
        <div className="brief-score-summary">
          <div className="brief-score-header">
            <span>品質スコア</span>
            <strong>{score.total} / 100</strong>
          </div>
          {score.deductions.length > 0 && (
            <ul className="brief-score-deductions">
              {score.deductions.slice(0, 3).map((d, idx) => (
                <li key={`${d.rule_id}-${idx}`}>
                  <span>[{d.rule_id}]</span> -{d.points}点
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      <div className="brief-section">
        <div className="brief-section-title">ワンショット・プリセット</div>
        <div className="brief-preset-grid">
          {ONESHOT_PRESETS.map((preset) => (
            <button
              key={preset.label}
              type="button"
              className="palette-btn brief-preset-btn"
              onClick={() =>
                commitBrief(
                  { ...brief, priority_ranking: [...preset.ranking] },
                  `プリセット適用: ${preset.label}`,
                )
              }
            >
              {preset.label}
            </button>
          ))}
        </div>
      </div>

      <div className="brief-section">
        <div className="brief-section-title">7軸の優先順位（上が最優先）</div>
        <ol className="brief-ranking-list">
          {brief.priority_ranking.map((axis, idx) => {
            const axisScore = score?.axis_scores?.[axis];
            return (
              <li key={axis} className="brief-ranking-item" data-axis={axis}>
                <span className="brief-rank-num">{idx + 1}.</span>
                <span className="brief-axis-label">
                  {DESIGN_PRINCIPLE_LABELS[axis]}
                </span>
                {axisScore !== undefined && (
                  <span
                    className={`brief-axis-score ${
                      axisScore >= 80 ? "good" : axisScore >= 60 ? "warn" : "low"
                    }`}
                  >
                    {axisScore}
                  </span>
                )}
                <span className="brief-rank-controls">
                  <button
                    type="button"
                    aria-label={`${DESIGN_PRINCIPLE_LABELS[axis]}を上げる`}
                    disabled={idx === 0}
                    onClick={() => handleMoveAxis(idx, -1)}
                  >
                    ↑
                  </button>
                  <button
                    type="button"
                    aria-label={`${DESIGN_PRINCIPLE_LABELS[axis]}を下げる`}
                    disabled={idx === brief.priority_ranking.length - 1}
                    onClick={() => handleMoveAxis(idx, 1)}
                  >
                    ↓
                  </button>
                </span>
              </li>
            );
          })}
        </ol>
      </div>

      <div className="brief-section">
        <div className="brief-section-title">
          必須要望 ({brief.must_haves.length}/{MAX_MUST_HAVES})
        </div>
        <div className="brief-tag-list">
          {brief.must_haves.map((tag, idx) => (
            <span key={`${tag}-${idx}`} className="brief-tag">
              {tag}
              <button
                type="button"
                aria-label={`必須要望「${tag}」を削除`}
                onClick={() => handleRemoveTag("must_haves", idx)}
              >
                ×
              </button>
            </span>
          ))}
        </div>
        <form
          className="brief-tag-form"
          onSubmit={(e) => {
            e.preventDefault();
            handleAddTag("must_haves", mustInput);
          }}
        >
          <input
            type="text"
            aria-label="必須要望を追加"
            placeholder="例: 南向きLDK"
            value={mustInput}
            maxLength={MAX_ITEM_CHARS}
            disabled={brief.must_haves.length >= MAX_MUST_HAVES}
            onChange={(e) => setMustInput(e.target.value)}
          />
          <button
            type="submit"
            disabled={!mustInput.trim() || brief.must_haves.length >= MAX_MUST_HAVES}
          >
            追加
          </button>
        </form>
      </div>

      <div className="brief-section">
        <div className="brief-section-title">
          避けたい事項 ({brief.avoid_list.length}/{MAX_AVOIDS})
        </div>
        <div className="brief-tag-list">
          {brief.avoid_list.map((tag, idx) => (
            <span key={`${tag}-${idx}`} className="brief-tag avoid">
              {tag}
              <button
                type="button"
                aria-label={`回避事項「${tag}」を削除`}
                onClick={() => handleRemoveTag("avoid_list", idx)}
              >
                ×
              </button>
            </span>
          ))}
        </div>
        <form
          className="brief-tag-form"
          onSubmit={(e) => {
            e.preventDefault();
            handleAddTag("avoid_list", avoidInput);
          }}
        >
          <input
            type="text"
            aria-label="回避事項を追加"
            placeholder="例: リビング横トイレ"
            value={avoidInput}
            maxLength={MAX_ITEM_CHARS}
            disabled={brief.avoid_list.length >= MAX_AVOIDS}
            onChange={(e) => setAvoidInput(e.target.value)}
          />
          <button
            type="submit"
            disabled={!avoidInput.trim() || brief.avoid_list.length >= MAX_AVOIDS}
          >
            追加
          </button>
        </form>
      </div>

      <div className="brief-section">
        <div className="brief-section-title">
          競合時の判断基準 ({Array.from(currentTradeoff).length}/{MAX_TRADEOFF_CHARS})
        </div>
        <textarea
          aria-label="競合時の判断基準要約"
          rows={3}
          value={currentTradeoff}
          maxLength={MAX_TRADEOFF_CHARS}
          placeholder="例: 収納と動線を優先し、廊下は最小限にする"
          onChange={(e) => setTradeoffDraft(e.target.value)}
        />
        <button
          type="button"
          className="btn-secondary brief-apply-btn"
          disabled={tradeoffDraft === null || tradeoffDraft === brief.tradeoff_summary}
          onClick={() => {
            const clipped = Array.from(currentTradeoff)
              .slice(0, MAX_TRADEOFF_CHARS)
              .join("");
            commitBrief(
              { ...brief, tradeoff_summary: clipped },
              "トレードオフ判断基準を更新",
            );
            setTradeoffDraft(null);
          }}
        >
          要約を反映
        </button>
      </div>

      <div className="brief-section" data-testid="circulation-preferences-section">
        <div className="brief-section-title">動線方針</div>
        <label className="brief-checkbox-row">
          <input
            type="checkbox"
            checked={circ.allow_separate_bath_and_washroom}
            onChange={(e) =>
              commitCirculation(
                {
                  ...circ,
                  allow_separate_bath_and_washroom: e.target.checked,
                },
                "浴室と洗面の分離許容を変更",
              )
            }
          />
          <span>浴室と洗面脱衣の分離を許容（CIRC-002 抑止）</span>
        </label>
        <label className="brief-checkbox-row">
          <input
            type="checkbox"
            checked={circ.strict_toilet_isolation}
            onChange={(e) =>
              commitCirculation(
                { ...circ, strict_toilet_isolation: e.target.checked },
                "トイレ分離の厳格モードを変更",
              )
            }
          />
          <span>トイレの LDK 直結・寝室経由をエラー扱い（CIRC-004 厳格化）</span>
        </label>

        <div className="brief-section-title" style={{ marginTop: 8 }}>
          生活動線シナリオ ({circ.lifestyle_goals.length})
        </div>
        {circ.lifestyle_goals.length > 0 && (
          <ul className="brief-goal-list">
            {circ.lifestyle_goals.map((g) => (
              <li key={g.id} className="brief-goal-item">
                <span>{g.name}</span>
                <select
                  aria-label={`${g.name}の優先度`}
                  value={g.priority}
                  onChange={(e) =>
                    commitCirculation(
                      {
                        ...circ,
                        lifestyle_goals: circ.lifestyle_goals.map((x) =>
                          x.id === g.id
                            ? {
                                ...x,
                                priority: e.target
                                  .value as CirculationGoalPriority,
                              }
                            : x,
                        ),
                      },
                      `生活動線「${g.name}」の優先度を変更`,
                    )
                  }
                >
                  <option value="prefer">推奨</option>
                  <option value="must">必須</option>
                </select>
                <button
                  type="button"
                  aria-label={`生活動線「${g.name}」を削除`}
                  onClick={() =>
                    commitCirculation(
                      {
                        ...circ,
                        lifestyle_goals: circ.lifestyle_goals.filter(
                          (x) => x.id !== g.id,
                        ),
                      },
                      `生活動線「${g.name}」を削除`,
                    )
                  }
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="brief-preset-grid">
          {CIRCULATION_TEMPLATES.filter(
            (t) => !circ.lifestyle_goals.some((g) => g.template_id === t.id),
          ).map((tpl) => (
            <button
              key={tpl.id}
              type="button"
              className="palette-btn brief-preset-btn"
              onClick={() =>
                commitCirculation(
                  {
                    ...circ,
                    lifestyle_goals: [
                      ...circ.lifestyle_goals,
                      {
                        id: tpl.id,
                        template_id: tpl.id,
                        name: tpl.label,
                        max_intermediate_rooms: tpl.defaultHops,
                        priority: "prefer",
                        rationale: tpl.rationale,
                      },
                    ],
                  },
                  `生活動線「${tpl.label}」を追加`,
                )
              }
            >
              + {tpl.label}
            </button>
          ))}
        </div>
      </div>
      <IntakeConditionsPanel
        viewModel={viewModel}
        onSaveDraft={
          onDispatchCommand
            ? (draft) => onDispatchCommand({ command: "save_intake_draft", draft })
            : undefined
        }
        onResumeDraft={
          onDispatchCommand
            ? () => onDispatchCommand({ command: "resume_intake_draft" })
            : undefined
        }
        onDiscardDraft={
          onDispatchCommand
            ? () => onDispatchCommand({ command: "discard_intake_draft" })
            : undefined
        }
        onApproveRequirements={
          onDispatchCommand
            ? (expectedBaseRevision, intake) =>
                onDispatchCommand({
                  command: "approve_intake_requirements",
                  expected_base_revision: expectedBaseRevision,
                  intake,
                })
            : undefined
        }
      />
    </div>
  );
}
