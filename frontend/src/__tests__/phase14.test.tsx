import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { UiCommand } from "../api/types";
import { computeFitViewport, mmToScreen } from "../canvas/coords";

describe("Phase 14: 初期1F・階追加・オートフィット・ショートカット", () => {
  it("T-F11: computeFitViewport が敷地境界ポリゴンを画面内に収める中心座標・倍率を返す", () => {
    const boundary = [
      { x: 0, y: 0 },
      { x: 15000, y: 0 },
      { x: 15000, y: 15000 },
      { x: 0, y: 15000 },
    ];
    const fit = computeFitViewport(boundary, 800, 600, 48);
    expect(fit.centerMm).toEqual({ x: 7500, y: 7500 });
    expect(fit.pxPerMm).toBeGreaterThan(0);

    const vp = {
      centerMm: fit.centerMm!,
      pxPerMm: fit.pxPerMm!,
      widthPx: 800,
      heightPx: 600,
    };
    for (const p of boundary) {
      const s = mmToScreen(p, vp);
      expect(s.sx).toBeGreaterThanOrEqual(47);
      expect(s.sx).toBeLessThanOrEqual(800 - 47);
      expect(s.sy).toBeGreaterThanOrEqual(47);
      expect(s.sy).toBeLessThanOrEqual(600 - 47);
    }
  });

  it("T-F08: [+階追加] で AddFloor が発行され、2F へ切り替えられる", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const inner = createInMemoryMockClient(vm);
    const sent: UiCommand[] = [];

    const client: HapClient = {
      ...inner,
      async dispatchCommand(command) {
        sent.push(command);
        if (
          command.command === "apply_human_patch" &&
          command.batch.operations[0]?.op === "add_floor"
        ) {
          const added = command.batch.operations[0].floor;
          const res = await inner.dispatchCommand(command);
          res.view_model.floorplan.floors.push({
            id: added.id,
            floor_index: added.floor_index,
            name: added.name,
            fl_elevation_mm: added.fl_elevation,
            floor_height_mm: added.floor_height,
            default_ceiling_height_mm: added.default_ceiling_height,
            rooms: [],
            walls: [],
            columns: [],
            openings: [],
            stairs: [],
            is_locked: false,
          });
          // inner 側状態も更新されるよう同期
          const current = await inner.getViewModel();
          current.floorplan.floors = res.view_model.floorplan.floors;
          return res;
        }
        return inner.dispatchCommand(command);
      },
    };

    // ResizeObserver モック
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const addFloorBtn = await screen.findByRole("button", { name: "新しい階を追加" });
    await user.click(addFloorBtn);

    await waitFor(() => {
      const addFloorCmd = sent.find(
        (c) =>
          c.command === "apply_human_patch" &&
          c.batch.operations.some((op) => op.op === "add_floor"),
      );
      expect(addFloorCmd).toBeDefined();
      const setActive = sent.find((c) => c.command === "set_active_floor");
      expect(setActive).toBeDefined();
    });
  });
});
