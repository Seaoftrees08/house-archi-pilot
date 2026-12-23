import type { ViewModel } from "../api/types";
import { formatArea } from "../canvas/coords";
import { useUiStore } from "../store/uiStore";

interface StatusBarProps {
  viewModel: ViewModel;
}

export function StatusBar({ viewModel }: StatusBarProps) {
  const statusMessage = useUiStore((s) => s.statusMessage);
  const areaUnit = useUiStore((s) => s.areaUnit);
  const summary = viewModel.estimate.summary;
  const siteRatios = viewModel.estimate.site_ratios ?? null;
  const { is_dirty, revision, module_grid } = viewModel.properties;

  const gridLabel =
    module_grid.kind === "shaku910"
      ? "尺モジュール (910mm)"
      : module_grid.kind === "meter1000"
        ? "メーター (1000mm)"
        : `カスタム (${module_grid.pitch}mm)`;

  const covOver =
    siteRatios !== null &&
    siteRatios.building_coverage_percent >
      siteRatios.building_coverage_limit_percent + 1e-6;
  const farOver =
    siteRatios !== null &&
    siteRatios.floor_area_ratio_percent >
      siteRatios.floor_area_ratio_limit_percent + 1e-6;

  return (
    <footer className="status-bar">
      <div className="status-group">
        {summary ? (
          <>
            <span>
              延床:{" "}
              {formatArea(
                summary.total_floor_area_m2,
                areaUnit,
                module_grid,
              )}{" "}
              (
              {areaUnit === "tsubo"
                ? `${summary.total_floor_area_m2.toFixed(2)} m²`
                : `${summary.tsubo.toFixed(2)}坪`}
              )
            </span>
            <span>
              概算: {summary.estimated_price_jpy.toLocaleString("ja-JP")}円
            </span>
          </>
        ) : (
          <span>延床: -- m² | 概算: --円</span>
        )}
        {siteRatios && (
          <>
            {siteRatios.floor_tsubo_breakdown.length > 0 && (
              <span data-testid="status-floor-tsubo">
                {siteRatios.floor_tsubo_breakdown
                  .map((ft) => `${ft.floor_name}:${ft.tsubo.toFixed(1)}坪`)
                  .join(" ")}
              </span>
            )}
            <span
              data-testid="status-coverage-ratio"
              className={covOver ? "ratio-exceeded" : ""}
              style={covOver ? { color: "#f87171", fontWeight: 600 } : undefined}
            >
              建ぺい:{siteRatios.building_coverage_percent.toFixed(1)}%/
              {siteRatios.building_coverage_limit_percent.toFixed(0)}%
            </span>
            <span
              data-testid="status-far-ratio"
              className={farOver ? "ratio-exceeded" : ""}
              style={farOver ? { color: "#f87171", fontWeight: 600 } : undefined}
            >
              容積:{siteRatios.floor_area_ratio_percent.toFixed(1)}%/
              {siteRatios.floor_area_ratio_limit_percent.toFixed(0)}%
            </span>
          </>
        )}
        <span>{gridLabel}</span>
        <span>rev.{revision}</span>
        {is_dirty && <span className="dirty-badge">未保存*</span>}
      </div>
      {statusMessage && <div className="status-msg">{statusMessage}</div>}
    </footer>
  );
}
