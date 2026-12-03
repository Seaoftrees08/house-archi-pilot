import { useEffect, useRef, useState } from "react";
import type { PatchBatch, RoofKind, ViewModel } from "../api/types";

interface SiteConfigTabProps {
  viewModel: ViewModel;
  onApplyHumanPatch: (batch: PatchBatch) => void;
}

export function SiteConfigTab({
  viewModel,
  onApplyHumanPatch,
}: SiteConfigTabProps) {
  const { site, roof } = viewModel.floorplan;
  const revision = viewModel.properties.revision;
  const syncKey = `${viewModel.properties.current_file_path ?? ""}:${viewModel.properties.project_name}:${viewModel.properties.active_floor_id ?? ""}:${revision}:${JSON.stringify(site)}:${JSON.stringify(roof)}`;
  const lastSyncKeyRef = useRef<string>("");

  const [northAzimuth, setNorthAzimuth] = useState(site.north_azimuth_deg);
  const [coverageLimit, setCoverageLimit] = useState(
    site.regulations.building_coverage_limit_percent,
  );
  const [farLimit, setFarLimit] = useState(
    site.regulations.floor_area_ratio_limit_percent,
  );
  const [maxHeightText, setMaxHeightText] = useState(
    site.regulations.max_height !== null
      ? String(site.regulations.max_height)
      : "",
  );
  const [roofKind, setRoofKind] = useState<RoofKind>(roof.kind);
  const [roofPitch, setRoofPitch] = useState(roof.pitch_ratio_tenths);

  // ViewModel の単なる再取得で入力中の値をリセットせず、プロジェクト切替や実データ変化時のみ同期する
  useEffect(() => {
    if (lastSyncKeyRef.current === syncKey) return;
    lastSyncKeyRef.current = syncKey;
    setNorthAzimuth(site.north_azimuth_deg);
    setCoverageLimit(site.regulations.building_coverage_limit_percent);
    setFarLimit(site.regulations.floor_area_ratio_limit_percent);
    setMaxHeightText(
      site.regulations.max_height !== null
        ? String(site.regulations.max_height)
        : "",
    );
    setRoofKind(roof.kind);
    setRoofPitch(roof.pitch_ratio_tenths);
  }, [syncKey, site, roof]);

  return (
    <div className="site-config-tab">
      <h2>敷地・配置・法規制条件</h2>

      <form
        className="site-form"
        onSubmit={(e) => {
          e.preventDefault();
          const trimmedMaxHeight = maxHeightText.trim();
          const parsedMaxHeight =
            trimmedMaxHeight === ""
              ? null
              : Math.max(1, Math.round(Number(trimmedMaxHeight)));
          onApplyHumanPatch({
            idempotency_key: crypto.randomUUID(),
            source: "human",
            description: "敷地・法規制条件を更新",
            operations: [
              {
                op: "update_site",
                site: {
                  boundary: site.boundary,
                  north_azimuth_deg: northAzimuth,
                  road_edges: site.road_edges,
                  regulations: {
                    building_coverage_limit_percent: coverageLimit,
                    floor_area_ratio_limit_percent: farLimit,
                    max_height: Number.isFinite(parsedMaxHeight)
                      ? parsedMaxHeight
                      : null,
                    north_slant: site.regulations.north_slant,
                  },
                },
              },
            ],
          });
        }}
      >
        <label>
          真北方位角 (deg, 0〜360未満)
          <input
            type="number"
            step="0.5"
            min={0}
            max={359.9}
            disabled={site.is_locked}
            value={northAzimuth}
            onChange={(e) => setNorthAzimuth(Number(e.target.value))}
          />
        </label>
        <label>
          建ぺい率上限 (%)
          <input
            type="number"
            min={1}
            max={100}
            disabled={site.is_locked}
            value={coverageLimit}
            onChange={(e) => setCoverageLimit(Number(e.target.value))}
          />
        </label>
        <label>
          容積率上限 (%)
          <input
            type="number"
            min={10}
            max={1000}
            disabled={site.is_locked}
            value={farLimit}
            onChange={(e) => setFarLimit(Number(e.target.value))}
          />
        </label>
        <label>
          絶対高さ制限 (mm・空欄で制限なし)
          <input
            type="number"
            step={1}
            min={1}
            disabled={site.is_locked}
            value={maxHeightText}
            onChange={(e) => setMaxHeightText(e.target.value)}
            placeholder="制限なし"
          />
        </label>
        <button type="submit" disabled={site.is_locked}>
          {site.is_locked ? "敷地ロック中" : "敷地条件を保存"}
        </button>
      </form>

      <h2>屋根基本設定</h2>
      <form
        className="site-form"
        onSubmit={(e) => {
          e.preventDefault();
          onApplyHumanPatch({
            idempotency_key: crypto.randomUUID(),
            source: "human",
            description: "屋根条件を更新",
            operations: [
              {
                op: "update_roof",
                roof: {
                  kind: roofKind,
                  pitch_ratio_tenths: Math.max(0, Math.round(roofPitch)),
                  eaves_overhang: Math.round(roof.eaves_overhang_mm),
                  ridge_elevation: Math.round(roof.ridge_elevation_mm),
                  material_ref_id: roof.material_ref_id,
                },
              },
            ],
          });
        }}
      >
        <label>
          屋根形状
          <select
            value={roofKind}
            disabled={roof.is_locked}
            onChange={(e) => setRoofKind(e.target.value as RoofKind)}
          >
            <option value="gable">切妻 (Gable)</option>
            <option value="hip">寄棟 (Hip)</option>
            <option value="shed">片流れ (Shed)</option>
            <option value="flat">陸屋根 (Flat)</option>
          </select>
        </label>
        <label>
          勾配 (1/10寸単位: 35 = 3.5寸)
          <input
            type="number"
            step={1}
            min={0}
            max={120}
            disabled={roof.is_locked}
            value={roofPitch}
            onChange={(e) => setRoofPitch(Number(e.target.value))}
          />
        </label>
        <button type="submit" disabled={roof.is_locked}>
          {roof.is_locked ? "屋根ロック中" : "屋根設定を保存"}
        </button>
      </form>
    </div>
  );
}
