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
  const { is_dirty, revision, module_grid } = viewModel.properties;

  const gridLabel =
    module_grid.kind === "shaku910"
      ? "尺モジュール (910mm)"
      : module_grid.kind === "meter1000"
        ? "メーター (1000mm)"
        : `カスタム (${module_grid.pitch}mm)`;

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
        <span>{gridLabel}</span>
        <span>rev.{revision}</span>
        {is_dirty && <span className="dirty-badge">未保存*</span>}
      </div>
      {statusMessage && <div className="status-msg">{statusMessage}</div>}
    </footer>
  );
}
