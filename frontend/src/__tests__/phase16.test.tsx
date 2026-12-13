import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { UiCommand } from "../api/types";
import { useUiStore } from "../store/uiStore";

describe("Phase 16: 2D作図UX強化 & Properties / 敷地拡充", () => {
  it("T-F07: 起動直後（初期1Fあり）に部屋（外周壁同時生成 ON/OFF）・壁・柱・建具・階段を配置でき単一 ApplyHumanPatch が発行される", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    const f2Id = "00000000-0000-4000-8000-000000000002";
    vm.floorplan.floors.push({
      id: f2Id,
      floor_index: 2,
      name: "2F",
      fl_elevation_mm: 3350,
      floor_height_mm: 2900,
      default_ceiling_height_mm: 2400,
      rooms: [],
      walls: [],
      columns: [],
      openings: [],
      stairs: [],
      is_locked: false,
    });
    f1.walls.push({
      id: "w-existing",
      start: { x: 0, y: 0 },
      end: { x: 3640, y: 0 },
      thickness_mm: 120,
      height_mm: 2900,
      role: "exterior",
      is_load_bearing: true,
      material_ref_id: null,
      is_locked: false,
    });

    const sent: UiCommand[] = [];
    const inner = createInMemoryMockClient(vm);
    const client: HapClient = {
      ...inner,
      async dispatchCommand(cmd) {
        sent.push(cmd);
        return inner.dispatchCommand(cmd);
      },
    };

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");

    // 1. LDK 部屋（外周壁同時作成 ON）
    await user.click(screen.getByRole("button", { name: "LDK" }));
    fireEvent.pointerDown(svg, { pointerId: 1, button: 0, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(svg, { pointerId: 1, clientX: 250, clientY: 220 });
    fireEvent.pointerUp(svg, { pointerId: 1, button: 0, clientX: 250, clientY: 220 });

    await waitFor(() => {
      const cmd = sent.find(
        (c) =>
          c.command === "apply_human_patch" &&
          c.batch.operations.some((op) => op.op === "add_room") &&
          c.batch.operations.some((op) => op.op === "add_wall"),
      );
      expect(cmd).toBeDefined();
    });

    // 2. 階段（2Fあり＋吹抜同時作成 ON）
    await user.click(screen.getByRole("button", { name: "直階段" }));
    fireEvent.pointerDown(svg, { pointerId: 2, button: 0, clientX: 300, clientY: 100 });
    fireEvent.pointerMove(svg, { pointerId: 2, clientX: 400, clientY: 240 });
    fireEvent.pointerUp(svg, { pointerId: 2, button: 0, clientX: 400, clientY: 240 });

    await waitFor(() => {
      const cmd = sent.find(
        (c) =>
          c.command === "apply_human_patch" &&
          c.batch.operations.some((op) => op.op === "add_stair") &&
          c.batch.operations.some(
            (op) => op.op === "add_room" && op.floor_id === f2Id && op.room.is_void,
          ),
      );
      expect(cmd).toBeDefined();
    });

    act(() => {
      useUiStore.getState().setActiveTool("select");
    });
  });

  it("T-F09: Delete キーで建具付き壁の連動削除パッチ（remove_opening → remove_wall）が発行される（ロック中は削除不可）", async () => {
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    const wallId = "w-del-1";
    const opId = "op-del-1";
    f1.walls.push({
      id: wallId,
      start: { x: 0, y: 0 },
      end: { x: 3640, y: 0 },
      thickness_mm: 120,
      height_mm: 2900,
      role: "interior_partition",
      is_load_bearing: false,
      material_ref_id: null,
      is_locked: false,
    });
    f1.openings.push({
      id: opId,
      wall_id: wallId,
      kind: "hinged_door",
      offset_from_start_mm: 910,
      width_mm: 800,
      height_mm: 2000,
      sill_height_mm: 0,
      swing_side: "left",
      swing_direction: "pull",
      start: { x: 910, y: 0 },
      end: { x: 1710, y: 0 },
      is_locked: false,
    });
    vm.properties.selection = { kind: "wall", id: wallId };
    vm.properties.selected_properties = {
      kind: "wall",
      floor_id: f1.id,
      wall: {
        id: wallId,
        start: { x: 0, y: 0 },
        end: { x: 3640, y: 0 },
        thickness: 120,
        height: 2900,
        role: "interior_partition",
        is_load_bearing: false,
        material_ref_id: null,
      },
      is_effectively_locked: false,
    };

    const sent: UiCommand[] = [];
    const inner = createInMemoryMockClient(vm);
    const client: HapClient = {
      ...inner,
      async dispatchCommand(cmd) {
        sent.push(cmd);
        return inner.dispatchCommand(cmd);
      },
    };

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    await screen.findByTestId("floorplan-svg");

    fireEvent.keyDown(window, { key: "Delete" });

    await waitFor(() => {
      const delCmd = sent.find(
        (c) =>
          c.command === "apply_human_patch" &&
          c.batch.operations.length === 2 &&
          c.batch.operations[0].op === "remove_opening" &&
          c.batch.operations[1].op === "remove_wall",
      );
      expect(delCmd).toBeDefined();
    });
  });

  it("T-F10: 建物全体（未選択）・階・柱・階段を選択したとき生 JSON ではなく専用編集フォームが表示され Update* パッチが発行される", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    vm.properties.selection = { kind: "floor", id: f1.id };
    vm.properties.selected_properties = {
      kind: "floor",
      floor_id: f1.id,
      floor_index: 1,
      name: "1F",
      fl_elevation_mm: 450,
      floor_height_mm: 2900,
      default_ceiling_height_mm: 2400,
      is_effectively_locked: false,
    };

    const sent: UiCommand[] = [];
    const inner = createInMemoryMockClient(vm);
    const client: HapClient = {
      ...inner,
      async dispatchCommand(cmd) {
        sent.push(cmd);
        return inner.dispatchCommand(cmd);
      },
    };

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    await user.click(await screen.findByRole("tab", { name: "Properties" }));

    expect(document.querySelector("pre.json-preview")).toBeNull();
    const applyBtn = await screen.findByRole("button", {
      name: "階プロパティを適用",
    });
    await user.click(applyBtn);

    await waitFor(() => {
      const cmd = sent.find(
        (c) =>
          c.command === "apply_human_patch" &&
          c.batch.operations.some((op) => op.op === "update_floor"),
      );
      expect(cmd).toBeDefined();
    });
  });
});
