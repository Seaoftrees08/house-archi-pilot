import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";
import type { UiCommand } from "../api/types";
import { mmToScreen, screenToMm } from "../canvas/coords";
import { INITIAL_VIEWPORT, useUiStore } from "../store/uiStore";

describe("Phase 13: 2D間取りキャンバス座標変換・パッチ発行・診断ジャンプ・E2Eスモーク", () => {
  beforeEach(() => {
    useUiStore.setState({
      activeTool: "select",
      activeMainTab: "floorplan",
      rightSidebarTab: "ai_chat",
      bottomPanelTab: "diagnostics",
      settingsOpen: false,
      gridSnapEnabled: true,
      viewport: INITIAL_VIEWPORT,
      ghostPreview: { kind: "none" },
      highlightedTargetId: null,
      statusMessage: null,
    });
  });

  it("T-F04: mmToScreen と screenToMm がズーム・パン条件下で往復一致し、+Y北向きが画面上へ反転する", () => {
    const vp = {
      centerMm: { x: 4550, y: 3640 },
      pxPerMm: 0.08,
      widthPx: 1000,
      heightPx: 700,
    };

    const north = { x: 4550, y: 5460 };
    const south = { x: 4550, y: 1820 };
    const sNorth = mmToScreen(north, vp);
    const sSouth = mmToScreen(south, vp);

    // +Y (北) ほどスクリーン座標 sy は小さい (上方向)
    expect(sNorth.sy).toBeLessThan(sSouth.sy);
    expect(sNorth.sx).toBeCloseTo(500);

    // 往復一致
    const roundNorth = screenToMm(sNorth.sx, sNorth.sy, vp);
    const roundSouth = screenToMm(sSouth.sx, sSouth.sy, vp);
    expect(roundNorth).toEqual(north);
    expect(roundSouth).toEqual(south);
  });

  it("T-F05: 2点壁作成および部屋移動確定操作がドラッグ中は送信せず確定時に ApplyHumanPatch 1バッチのみを発行しメタデータを保持する", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const floorId = vm.floorplan.floors[0].id;
    const roomId = "00000000-0000-4000-8000-000000000099";
    vm.floorplan.floors[0].rooms.push({
      id: roomId,
      name: "和室",
      kind: "bedroom",
      polygon: [
        { x: 0, y: 0 },
        { x: 3640, y: 0 },
        { x: 3640, y: 3640 },
        { x: 0, y: 3640 },
      ],
      ceiling_height_override_mm: 2600,
      is_void: false,
      finish_ref_id: null,
      notes: "畳敷き指定",
      is_locked: false,
    });

    const dispatched: UiCommand[] = [];
    const baseClient = createInMemoryMockClient(vm);
    const client: HapClient = {
      ...baseClient,
      dispatchCommand: vi.fn(async (cmd) => {
        dispatched.push(cmd);
        return baseClient.dispatchCommand(cmd);
      }),
    };

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");

    // 1. 壁描画ツールで既存部屋の上からドラッグしても透過して add_wall 1バッチが発行される
    await user.click(screen.getByRole("button", { name: "壁" }));
    const roomGroupForDraw = screen.getByText("和室").closest("g")!;
    fireEvent.pointerDown(roomGroupForDraw, {
      pointerId: 1,
      button: 0,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.pointerMove(svg, { pointerId: 1, clientX: 300, clientY: 200 });
    expect(
      dispatched.filter((c) => c.command === "apply_human_patch"),
    ).toHaveLength(0);
    fireEvent.pointerUp(svg, {
      pointerId: 1,
      button: 0,
      clientX: 400,
      clientY: 200,
    });

    await waitFor(() =>
      expect(
        dispatched.filter((c) => c.command === "apply_human_patch"),
      ).toHaveLength(1),
    );
    const wallPatch = dispatched.find((c) => c.command === "apply_human_patch");
    expect(wallPatch).toBeDefined();
    if (wallPatch?.command === "apply_human_patch") {
      expect(wallPatch.batch.source).toBe("human");
      expect(wallPatch.batch.operations).toHaveLength(1);
      expect(wallPatch.batch.operations[0].op).toBe("add_wall");
    }

    // 2. 選択ツールで未選択の部屋を即ドラッグ移動しても kind / notes / ceiling_height_override が保持されること
    dispatched.length = 0;
    await user.click(screen.getByRole("button", { name: "選択" }));
    const roomText = screen.getByText("和室");
    const roomGroup = roomText.closest("g")!;
    fireEvent.pointerDown(roomGroup, {
      pointerId: 2,
      button: 0,
      clientX: 250,
      clientY: 300,
    });
    fireEvent.pointerMove(svg, { pointerId: 2, clientX: 350, clientY: 300 });
    expect(
      dispatched.filter((c) => c.command === "apply_human_patch"),
    ).toHaveLength(0);
    fireEvent.pointerUp(svg, {
      pointerId: 2,
      button: 0,
      clientX: 350,
      clientY: 300,
    });

    await waitFor(() =>
      expect(
        dispatched.filter((c) => c.command === "apply_human_patch"),
      ).toHaveLength(1),
    );
    const movePatch = dispatched.find((c) => c.command === "apply_human_patch");
    if (movePatch?.command === "apply_human_patch") {
      expect(movePatch.batch.operations[0]).toMatchObject({
        op: "update_room",
        floor_id: floorId,
        room: {
          id: roomId,
          kind: "bedroom",
          ceiling_height_override: 2600,
          notes: "畳敷き指定",
        },
      });
    }
  });

  it("T-F06: 診断パネルクリックで該当階へ切り替わり viewport.centerMm が診断 location へ移動し別階AI差分は描かない", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const floor1Id = vm.floorplan.floors[0].id;
    const floor2Id = "00000000-0000-4000-8000-000000000002";
    vm.floorplan.floors.push({
      id: floor2Id,
      floor_index: 2,
      name: "2F",
      fl_elevation_mm: 3350,
      floor_height_mm: 2800,
      default_ceiling_height_mm: 2400,
      rooms: [],
      walls: [],
      columns: [],
      openings: [],
      stairs: [],
      is_locked: false,
    });
    vm.properties.active_floor_id = floor1Id;
    vm.pending_ai_diff = {
      run_id: "r-floor2",
      base_revision: 0,
      idempotency_key: "k-floor2",
      rationale: "2Fのみ壁追加",
      operations: [
        {
          op: "add_wall",
          floor_id: floor2Id,
          wall: {
            id: "w-2f",
            start: { x: 0, y: 0 },
            end: { x: 1820, y: 0 },
            thickness: 120,
            height: 2800,
            role: "interior_partition",
            is_load_bearing: false,
            material_ref_id: null,
          },
        },
      ],
    };
    vm.diagnostics.report.diagnostics.push({
      rule_id: "WALL-003",
      severity: "error",
      floor_id: floor2Id,
      target_ids: ["wall-target-1"],
      location: { x: 7280, y: 1820 },
      message: "2F外壁が下階壁からずれています",
      expected: null,
      actual: null,
    });

    const dispatched: UiCommand[] = [];
    const baseClient = createInMemoryMockClient(vm);
    const client: HapClient = {
      ...baseClient,
      dispatchCommand: vi.fn(async (cmd) => {
        dispatched.push(cmd);
        return baseClient.dispatchCommand(cmd);
      }),
    };

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");
    // 1F 表示中は 2F 向けの AI 差分線を描画しないこと
    expect(
      svg.querySelector('[data-layer="ai-diff-overlay"] line'),
    ).toBeNull();

    const diagBtn = await screen.findByRole("button", {
      name: /WALL-003/,
    });
    await user.click(diagBtn);

    await waitFor(() =>
      expect(dispatched).toContainEqual({
        command: "set_active_floor",
        floor_id: floor2Id,
      }),
    );
    expect(useUiStore.getState().viewport.centerMm).toEqual({
      x: 7280,
      y: 1820,
    });
    expect(useUiStore.getState().highlightedTargetId).toBe("wall-target-1");
  });

  it("E2Eスモーク: 新規プロジェクト → 部屋追加 → AI提案プレビュー描画 → 承認 → .hap-savefile 保存", async () => {
    const user = userEvent.setup();
    let currentVm = createDefaultMockViewModel();
    const floorId = currentVm.floorplan.floors[0].id;
    const dispatched: UiCommand[] = [];

    const client: HapClient = {
      async getViewModel() {
        return structuredClone(currentVm);
      },
      async dispatchCommand(command) {
        dispatched.push(command);
        if (command.command === "new_project") {
          currentVm = createDefaultMockViewModel(command.name, command.grid);
        } else if (command.command === "apply_human_patch") {
          currentVm.properties.revision += 1;
          currentVm.properties.is_dirty = true;
          for (const op of command.batch.operations) {
            if (op.op === "add_room") {
              currentVm.floorplan.floors[0].rooms.push({
                id: op.room.id,
                name: op.room.name,
                kind: op.room.kind,
                polygon: op.room.polygon,
                ceiling_height_override_mm: op.room.ceiling_height_override,
                is_void: op.room.is_void,
                finish_ref_id: op.room.finish_ref_id,
                notes: op.room.notes,
                is_locked: false,
              });
            }
          }
        } else if (command.command === "approve_ai_proposal") {
          currentVm.properties.revision += 1;
          currentVm.properties.is_dirty = true;
          currentVm.pending_ai_diff = null;
          currentVm.ai_state = {
            state: "applied",
            run_id: command.run_id,
            revision: currentVm.properties.revision,
          };
        } else if (command.command === "save_project") {
          currentVm.properties.is_dirty = false;
          currentVm.properties.current_file_path = command.path;
        }
        return { events: [], view_model: structuredClone(currentVm) };
      },
      async submitAiPrompt() {
        currentVm.pending_ai_diff = {
          run_id: "e2e-run-1",
          base_revision: currentVm.properties.revision,
          idempotency_key: "e2e-idem-1",
          rationale: "リビング境界壁を提案",
          operations: [
            {
              op: "add_wall",
              floor_id: floorId,
              wall: {
                id: "e2e-wall-1",
                start: { x: 0, y: 0 },
                end: { x: 3640, y: 0 },
                thickness: 120,
                height: 2900,
                role: "exterior",
                is_load_bearing: true,
                material_ref_id: null,
              },
            },
          ],
        };
        currentVm.ai_state = {
          state: "waiting_for_approval",
          run_id: "e2e-run-1",
          base_revision: currentVm.properties.revision,
          batch: {
            idempotency_key: "e2e-idem-1",
            source: "ai_proposal",
            description: "リビング境界壁を提案",
            operations: currentVm.pending_ai_diff.operations,
          },
          rationale: "リビング境界壁を提案",
          report: { diagnostics: [] },
        };
        return { events: [], view_model: structuredClone(currentVm) };
      },
      async cancelAiPrompt() {
        return false;
      },
      async getAiSettings() {
        return {
          settings: currentVm.ai_settings,
          configured_secret_keys: [],
        };
      },
      async updateAiSettings(settings) {
        currentVm.ai_settings = settings;
        return { settings, configured_secret_keys: [] };
      },
      async storeApiKey(keyId) {
        return { key_id: keyId };
      },
      async deleteApiKey() {},
      async pickOpenFile() {
        return null;
      },
      async pickSaveFile() {
        return "C:\\temp\\my-house.hap-savefile";
      },
      async listenDomainEvents() {
        return () => {};
      },
    };

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");

    // 1. 新規プロジェクト
    await user.click(screen.getByRole("button", { name: "新規" }));
    // 2. 部屋追加ドラッグ
    await user.click(screen.getByRole("button", { name: "部屋" }));
    fireEvent.pointerDown(svg, {
      pointerId: 3,
      button: 0,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.pointerMove(svg, { pointerId: 3, clientX: 350, clientY: 320 });
    fireEvent.pointerUp(svg, {
      pointerId: 3,
      button: 0,
      clientX: 350,
      clientY: 320,
    });

    await waitFor(() =>
      expect(
        dispatched.some((c) => c.command === "apply_human_patch"),
      ).toBe(true),
    );

    // 3. AI提案生成 -> キャンバス差分オーバーレイ + 承認カード表示
    await user.type(
      screen.getByLabelText("AIへの設計指示"),
      "南側に外壁を追加して",
    );
    await user.click(screen.getByRole("button", { name: "AI提案を生成" }));
    await screen.findByTestId("ai-diff-preview-card");
    expect(
      svg.querySelector('[data-layer="ai-diff-overlay"] line'),
    ).not.toBeNull();

    // 4. 承認して適用
    await user.click(screen.getByRole("button", { name: "承認して適用" }));
    await waitFor(() =>
      expect(
        dispatched.some((c) => c.command === "approve_ai_proposal"),
      ).toBe(true),
    );

    // 5. 保存 (.hap-savefile)
    await user.click(screen.getByRole("button", { name: /保存/ }));
    await waitFor(() =>
      expect(dispatched).toContainEqual({
        command: "save_project",
        path: "C:\\temp\\my-house.hap-savefile",
      }),
    );
  });

  it("レビュー回帰: ドア円弧 sweep-flag 方向・異 pointerId 無視・同一 revision 別プロジェクト時の SiteConfigTab 再同期", async () => {
    const user = userEvent.setup();
    const vmA = createDefaultMockViewModel("案件A");
    vmA.floorplan.floors[0].openings.push({
      id: "door-1",
      wall_id: "wall-1",
      kind: "hinged_door",
      offset_from_start_mm: 0,
      width_mm: 910,
      height_mm: 2000,
      sill_height_mm: 0,
      swing_side: "left",
      swing_direction: "pull",
      start: { x: 0, y: 0 },
      end: { x: 910, y: 0 },
      is_locked: false,
    });
    vmA.floorplan.site.north_azimuth_deg = 15;

    const vmB = createDefaultMockViewModel("案件B");
    vmB.properties.current_file_path = "C:\\temp\\b.hap-savefile";
    vmB.floorplan.site.north_azimuth_deg = 45;

    let activeVm = structuredClone(vmA);
    const dispatched: UiCommand[] = [];
    const client: HapClient = {
      ...createInMemoryMockClient(vmA),
      async getViewModel() {
        return structuredClone(activeVm);
      },
      async pickOpenFile() {
        return "C:\\temp\\b.hap-savefile";
      },
      async dispatchCommand(command) {
        dispatched.push(command);
        if (command.command === "open_project") {
          activeVm = structuredClone(vmB);
        }
        return { events: [], view_model: structuredClone(activeVm) };
      },
    };

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");

    // 1. 片開きドア (left/pull -> sign=+1) の SVG 円弧 sweep-flag が外向き (0) であること
    const doorPath = svg.querySelector('[data-layer="openings"] path');
    expect(doorPath).not.toBeNull();
    expect(doorPath?.getAttribute("d")).toMatch(/A\s+[\d.]+\s+[\d.]+\s+0\s+0\s+0\s+/);

    // 2. ドラッグ中に別の pointerId=99 の pointerUp が来ても途中確定せず、pointerId=10 で確定すること
    await user.click(screen.getByRole("button", { name: "壁" }));
    fireEvent.pointerDown(svg, {
      pointerId: 10,
      button: 0,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.pointerUp(svg, {
      pointerId: 99,
      button: 0,
      clientX: 400,
      clientY: 200,
    });
    expect(
      dispatched.filter((c) => c.command === "apply_human_patch"),
    ).toHaveLength(0);
    fireEvent.pointerUp(svg, {
      pointerId: 10,
      button: 0,
      clientX: 400,
      clientY: 200,
    });
    await waitFor(() =>
      expect(
        dispatched.filter((c) => c.command === "apply_human_patch"),
      ).toHaveLength(1),
    );

    // 3. SiteConfigTab 表示中に同一 revision (0) の別プロジェクトを開くとフォーム値が更新されること
    await user.click(screen.getByRole("tab", { name: "敷地・配置条件" }));
    const northInput = (await screen.findByLabelText(
      /真北方位角/,
    )) as HTMLInputElement;
    expect(northInput.value).toBe("15");

    await user.click(screen.getByRole("button", { name: "開く" }));
    await waitFor(() => expect(northInput.value).toBe("45"));
  });
});
