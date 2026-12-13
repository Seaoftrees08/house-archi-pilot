import { useEffect, useRef, useState } from "react";
import type {
  PatchBatch,
  Point2,
  RoadEdge,
  RoofKind,
  ViewModel,
} from "../api/types";

interface SiteConfigTabProps {
  viewModel: ViewModel;
  onApplyHumanPatch: (batch: PatchBatch) => void;
}

export function SiteConfigTab({
  viewModel,
  onApplyHumanPatch,
}: SiteConfigTabProps) {
  const { site, roof, building_footprint_offset } = viewModel.floorplan;
  const revision = viewModel.properties.revision;
  const syncKey = `${viewModel.properties.current_file_path ?? ""}:${viewModel.properties.project_name}:${viewModel.properties.active_floor_id ?? ""}:${revision}:${JSON.stringify(site)}:${JSON.stringify(roof)}:${JSON.stringify(building_footprint_offset)}`;
  const lastSyncKeyRef = useRef<string>("");

  const [boundary, setBoundary] = useState<Point2[]>(site.boundary);
  const [rectWidth, setRectWidth] = useState<number>(15000);
  const [rectDepth, setRectDepth] = useState<number>(15000);
  const [roadEdges, setRoadEdges] = useState<RoadEdge[]>(site.road_edges);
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
  const [offsetX, setOffsetX] = useState(building_footprint_offset.x);
  const [offsetY, setOffsetY] = useState(building_footprint_offset.y);
  const [roofKind, setRoofKind] = useState<RoofKind>(roof.kind);
  const [roofPitch, setRoofPitch] = useState(roof.pitch_ratio_tenths);
  const [roofEaves, setRoofEaves] = useState(roof.eaves_overhang_mm);
  const [roofRidge, setRoofRidge] = useState(roof.ridge_elevation_mm);

  useEffect(() => {
    if (lastSyncKeyRef.current === syncKey) return;
    lastSyncKeyRef.current = syncKey;
    setBoundary(site.boundary);
    if (site.boundary.length >= 2) {
      const xs = site.boundary.map((p) => p.x);
      const ys = site.boundary.map((p) => p.y);
      setRectWidth(Math.max(1000, Math.max(...xs) - Math.min(...xs)));
      setRectDepth(Math.max(1000, Math.max(...ys) - Math.min(...ys)));
    }
    setRoadEdges(site.road_edges);
    setNorthAzimuth(site.north_azimuth_deg);
    setCoverageLimit(site.regulations.building_coverage_limit_percent);
    setFarLimit(site.regulations.floor_area_ratio_limit_percent);
    setMaxHeightText(
      site.regulations.max_height !== null
        ? String(site.regulations.max_height)
        : "",
    );
    setOffsetX(building_footprint_offset.x);
    setOffsetY(building_footprint_offset.y);
    setRoofKind(roof.kind);
    setRoofPitch(roof.pitch_ratio_tenths);
    setRoofEaves(roof.eaves_overhang_mm);
    setRoofRidge(roof.ridge_elevation_mm);
  }, [syncKey, site, roof, building_footprint_offset]);

  const applySitePatch = (
    nextBoundary: Point2[],
    nextRoadEdges: RoadEdge[],
  ) => {
    const trimmedMaxHeight = maxHeightText.trim();
    const parsedMaxHeight =
      trimmedMaxHeight === ""
        ? null
        : Math.max(1, Math.round(Number(trimmedMaxHeight)));
    onApplyHumanPatch({
      idempotency_key: crypto.randomUUID(),
      source: "human",
      description: "敷地・配置・法規制条件を更新",
      operations: [
        {
          op: "update_site",
          site: {
            boundary: nextBoundary,
            north_azimuth_deg: northAzimuth,
            road_edges: nextRoadEdges,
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
  };

  return (
    <div className="site-config-tab">
      <h2>土地形状（敷地境界）</h2>
      <div className="site-form">
        <div className="inline-row">
          <label>
            間口 X (mm)
            <input
              type="number"
              min={1000}
              disabled={site.is_locked}
              value={rectWidth}
              onChange={(e) => setRectWidth(Number(e.target.value))}
            />
          </label>
          <label>
            奥行 Y (mm)
            <input
              type="number"
              min={1000}
              disabled={site.is_locked}
              value={rectDepth}
              onChange={(e) => setRectDepth(Number(e.target.value))}
            />
          </label>
          <button
            type="button"
            disabled={site.is_locked}
            onClick={() => {
              const w = Math.max(1000, Math.round(rectWidth));
              const d = Math.max(1000, Math.round(rectDepth));
              const nextBoundary: Point2[] = [
                { x: 0, y: 0 },
                { x: w, y: 0 },
                { x: w, y: d },
                { x: 0, y: d },
              ];
              setBoundary(nextBoundary);
              applySitePatch(nextBoundary, roadEdges);
            }}
          >
            矩形を適用
          </button>
        </div>

        <div className="site-table-wrap">
          <table className="site-table">
            <thead>
              <tr>
                <th>#</th>
                <th>X (mm)</th>
                <th>Y (mm)</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {boundary.map((pt, idx) => (
                <tr key={`pt-${idx}`}>
                  <td>{idx}</td>
                  <td>
                    <input
                      type="number"
                      disabled={site.is_locked}
                      value={pt.x}
                      onChange={(e) => {
                        const next = [...boundary];
                        next[idx] = { ...pt, x: Math.round(Number(e.target.value)) };
                        setBoundary(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      type="number"
                      disabled={site.is_locked}
                      value={pt.y}
                      onChange={(e) => {
                        const next = [...boundary];
                        next[idx] = { ...pt, y: Math.round(Number(e.target.value)) };
                        setBoundary(next);
                      }}
                    />
                  </td>
                  <td>
                    <button
                      type="button"
                      disabled={site.is_locked || boundary.length <= 3}
                      onClick={() =>
                        setBoundary(boundary.filter((_, i) => i !== idx))
                      }
                    >
                      削除
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="inline-row">
          <button
            type="button"
            disabled={site.is_locked}
            onClick={() =>
              setBoundary([...boundary, { x: 0, y: 0 }])
            }
          >
            +頂点追加
          </button>
        </div>
      </div>

      <h2>道路付け（接道辺）</h2>
      <div className="site-form">
        <div className="site-table-wrap">
          <table className="site-table">
            <thead>
              <tr>
                <th>辺Index</th>
                <th>道路幅員 (mm)</th>
                <th>セットバック</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {roadEdges.map((edge, idx) => (
                <tr key={`edge-${idx}`}>
                  <td>
                    <input
                      type="number"
                      min={0}
                      max={Math.max(0, boundary.length - 1)}
                      disabled={site.is_locked}
                      value={edge.edge_index}
                      onChange={(e) => {
                        const next = [...roadEdges];
                        next[idx] = {
                          ...edge,
                          edge_index: Math.max(0, Math.round(Number(e.target.value))),
                        };
                        setRoadEdges(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      type="number"
                      min={1000}
                      disabled={site.is_locked}
                      value={edge.width}
                      onChange={(e) => {
                        const next = [...roadEdges];
                        next[idx] = {
                          ...edge,
                          width: Math.max(1000, Math.round(Number(e.target.value))),
                        };
                        setRoadEdges(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      type="checkbox"
                      disabled={site.is_locked}
                      checked={edge.setback_required}
                      onChange={(e) => {
                        const next = [...roadEdges];
                        next[idx] = {
                          ...edge,
                          setback_required: e.target.checked,
                        };
                        setRoadEdges(next);
                      }}
                    />
                  </td>
                  <td>
                    <button
                      type="button"
                      disabled={site.is_locked}
                      onClick={() =>
                        setRoadEdges(roadEdges.filter((_, i) => i !== idx))
                      }
                    >
                      削除
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="inline-row">
          <button
            type="button"
            disabled={site.is_locked}
            onClick={() =>
              setRoadEdges([
                ...roadEdges,
                { edge_index: 0, width: 6000, setback_required: false },
              ])
            }
          >
            +接道辺追加
          </button>
        </div>
      </div>

      <h2>敷地・配置・法規制条件</h2>
      <form
        className="site-form"
        onSubmit={(e) => {
          e.preventDefault();
          applySitePatch(boundary, roadEdges);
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

      <h2>建物配置オフセット</h2>
      <form
        className="site-form"
        onSubmit={(e) => {
          e.preventDefault();
          onApplyHumanPatch({
            idempotency_key: crypto.randomUUID(),
            source: "human",
            description: "建物配置オフセットを更新",
            operations: [
              {
                op: "update_building_meta",
                building_footprint_offset: {
                  x: Math.round(offsetX),
                  y: Math.round(offsetY),
                },
                construction_method: viewModel.properties.construction_method,
                module_grid: viewModel.properties.module_grid,
              },
            ],
          });
        }}
      >
        <label>
          オフセット X (mm)
          <input
            type="number"
            value={offsetX}
            onChange={(e) => setOffsetX(Number(e.target.value))}
          />
        </label>
        <label>
          オフセット Y (mm)
          <input
            type="number"
            value={offsetY}
            onChange={(e) => setOffsetY(Number(e.target.value))}
          />
        </label>
        <button type="submit">建物配置を保存</button>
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
                  eaves_overhang: Math.max(0, Math.round(roofEaves)),
                  ridge_elevation: Math.max(1000, Math.round(roofRidge)),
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
        <label>
          軒の出 (mm)
          <input
            type="number"
            min={0}
            disabled={roof.is_locked}
            value={roofEaves}
            onChange={(e) => setRoofEaves(Number(e.target.value))}
          />
        </label>
        <label>
          棟高さ (mm)
          <input
            type="number"
            min={1000}
            disabled={roof.is_locked}
            value={roofRidge}
            onChange={(e) => setRoofRidge(Number(e.target.value))}
          />
        </label>
        <button type="submit" disabled={roof.is_locked}>
          {roof.is_locked ? "屋根ロック中" : "屋根設定を保存"}
        </button>
      </form>
    </div>
  );
}
