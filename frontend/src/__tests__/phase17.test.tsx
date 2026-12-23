import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../App";
import {
  createDefaultMockViewModel,
  createInMemoryMockClient,
  type HapClient,
} from "../api/client";

describe("Phase 17: AIチャットUI・Layer 8建具/複数階プレビュー", () => {
  it("T-F12: AiChatPanel でプロンプト送信すると会話履歴スレッドにユーザー発言と応答が記録される", async () => {
    const user = userEvent.setup();
    const client = createInMemoryMockClient();

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const chip = await screen.findByRole("button", {
      name: "家族4人・3LDKの要件を整理して提案して",
    });
    await user.click(chip);

    const textarea = screen.getByLabelText("AIへの設計指示") as HTMLTextAreaElement;
    expect(textarea.value).toBe("家族4人・3LDKの要件を整理して提案して");

    await user.click(screen.getByRole("button", { name: "AI提案を生成" }));

    await waitFor(() => {
      const timeline = screen.getByLabelText("AI会話履歴");
      expect(timeline).toHaveTextContent("家族4人・3LDKの要件を整理して提案して");
      expect(timeline).toHaveTextContent("モッククライアントでは実LLM通信を行いません");
    });
  });

  it("T-F13: Layer 8 で add_opening と add_floor 新規提案階の差分プレビューが描画される", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    const f1 = vm.floorplan.floors[0];
    const wallId = "w-1f-south";
    f1.walls.push({
      id: wallId,
      start: { x: 0, y: 0 },
      end: { x: 5460, y: 0 },
      thickness_mm: 120,
      height_mm: 2900,
      role: "exterior",
      is_load_bearing: true,
      material_ref_id: null,
      is_locked: false,
    });

    const newFloorId = "00000000-0000-4000-8000-000000000099";
    vm.pending_ai_diff = {
      run_id: "run-f17",
      base_revision: 0,
      idempotency_key: "key-f17",
      rationale: "1Fにドア追加＋2Fを新規提案",
      operations: [
        {
          op: "add_opening",
          floor_id: f1.id,
          opening: {
            id: "op-new-1",
            wall_id: wallId,
            kind: "hinged_door",
            offset_from_start: 910,
            width: 800,
            height: 2000,
            sill_height: 0,
            swing_side: "left",
            swing_direction: "pull",
          },
        },
        {
          op: "add_floor",
          floor: {
            id: newFloorId,
            floor_index: 2,
            name: "2F",
            fl_elevation: 3350,
            floor_height: 2900,
            default_ceiling_height: 2400,
            rooms: [
              {
                id: "r-2f-1",
                name: "主寝室",
                kind: "bedroom",
                polygon: [
                  { x: 0, y: 0 },
                  { x: 3640, y: 0 },
                  { x: 3640, y: 3640 },
                  { x: 0, y: 3640 },
                ],
                ceiling_height_override: null,
                is_void: false,
                finish_ref_id: null,
                notes: "",
              },
            ],
            walls: [],
            columns: [],
            openings: [],
            stairs: [],
          },
        },
      ],
    };

    const client: HapClient = createInMemoryMockClient(vm);
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const svg = await screen.findByTestId("floorplan-svg");

    // 1F では 1F 壁が Layer 5 に描画され、add_opening の緑破線とドア軌跡が Layer 8 に描画される
    expect(svg.querySelectorAll('[data-layer="walls-columns"] line').length).toBe(1);
    const overlay = svg.querySelector('[data-layer="ai-diff-overlay"]');
    expect(overlay).not.toBeNull();
    expect(overlay?.querySelector("line")).not.toBeNull();
    expect(overlay?.querySelector("path")).not.toBeNull();

    // プレビュー階切替バーで 2F (新規提案) に切り替えると 1F 背景は消え、2F の部屋ポリゴンが描画される
    const f2Tab = await screen.findByRole("button", { name: "2F (新規提案)" });
    await user.click(f2Tab);

    await waitFor(() => {
      expect(svg.querySelectorAll('[data-layer="walls-columns"] line').length).toBe(0);
      const updatedOverlay = svg.querySelector('[data-layer="ai-diff-overlay"]');
      expect(updatedOverlay?.querySelector("polygon")).not.toBeNull();
    });
  });

  it("レビュー修正: Enter送信 / Shift+Enter改行 / IME保護 および 安全Markdownレンダリング", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    vm.ai_chat_history = [
      {
        id: "m-md-1",
        role: "assistant",
        text: "### ヒアリング\n**希望部屋数**を教えてください\n- 3LDK\n- 4LDK",
        timestamp: "2026-12-13T00:00:00Z",
      },
    ];
    const client = createInMemoryMockClient(vm);
    const submitSpy = vi.spyOn(client, "submitAiPrompt");

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const timeline = await screen.findByLabelText("AI会話履歴");
    expect(timeline.querySelector(".md-heading")?.textContent).toBe("ヒアリング");
    expect(timeline.querySelector("strong")?.textContent).toBe("希望部屋数");
    expect(timeline.querySelectorAll(".md-list-item").length).toBe(2);

    const textarea = screen.getByLabelText("AIへの設計指示") as HTMLTextAreaElement;
    await user.type(textarea, "1行目");
    // IME 変換中は Enter で送信されない
    fireEvent.keyDown(textarea, { key: "Enter", isComposing: true });
    expect(submitSpy).not.toHaveBeenCalled();

    // Shift+Enter は送信されない
    await user.keyboard("{Shift>}{Enter}{/Shift}");
    expect(submitSpy).not.toHaveBeenCalled();

    // Enter で送信される
    await user.keyboard("{Enter}");
    await waitFor(() => expect(submitSpy).toHaveBeenCalledTimes(1));
  });

  it("質問カード UI: 単一質問はワンクリック即送信、複数質問は選択後にまとめて送信できる", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    vm.ai_chat_history = [
      {
        id: "m-q-single",
        role: "assistant",
        text: "階数を選んでください。",
        questions: [
          {
            id: "q1",
            question: "建物の階数",
            options: [{ label: "2階建て" }, { label: "平屋" }],
            multi_select: false,
          },
        ],
        timestamp: "2026-12-13T00:00:00Z",
      },
      {
        id: "m-q-multi",
        role: "assistant",
        text: "詳細を選択してください。",
        questions: [
          {
            id: "qa",
            question: "LDKのスタイル",
            options: [{ label: "一体型" }, { label: "独立キッチン" }],
            multi_select: false,
          },
          {
            id: "qb",
            question: "ベランダ階",
            options: [{ label: "2階" }, { label: "不要" }],
            multi_select: false,
          },
        ],
        timestamp: "2026-12-13T00:00:01Z",
      },
    ];
    const client = createInMemoryMockClient(vm);
    const submitSpy = vi.spyOn(client, "submitAiPrompt");

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const singleBtn = await screen.findByRole("button", { name: /2階建て/ });
    await user.click(singleBtn);
    await waitFor(() =>
      expect(submitSpy).toHaveBeenCalledWith("建物の階数: 2階建て", "medium"),
    );

    // 複数質問は 1/2 のみが表示され、未回答がある間は送信ボタンが disabled
    expect(screen.getByText("1 / 2")).toBeInTheDocument();
    const incompleteSubmit = screen.getByRole("button", {
      name: /選択した回答を送信 \(残り2問\)/,
    });
    expect(incompleteSubmit).toBeDisabled();

    // 「一体型」をクリックすると自動で 2/2 へページ送りされる（まだ残り1問なので disabled）
    await user.click(screen.getByRole("button", { name: /一体型/ }));
    expect(screen.getByText("2 / 2")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /選択した回答を送信 \(残り1問\)/ }),
    ).toBeDisabled();

    // 2問目では自由入力を使ってみると全問回答済みになり送信できる
    const customInput = screen.getByLabelText("ベランダ階の自由入力");
    await user.type(customInput, "1階ウッドデッキ");
    await user.click(
      screen.getByRole("button", { name: "選択した回答を送信" }),
    );
    await waitFor(() =>
      expect(submitSpy).toHaveBeenCalledWith(
        "- LDKのスタイル: 一体型\n- ベランダ階: 1階ウッドデッキ",
        "medium",
      ),
    );
  });

  it("生成中は送信ボタンが [■ 生成を停止] に切り替わり cancelAiPrompt を呼べる", async () => {
    const user = userEvent.setup();
    const inner = createInMemoryMockClient();
    let resolvePrompt!: () => void;
    const pendingPromise = new Promise<void>((r) => {
      resolvePrompt = r;
    });
    const cancelSpy = vi.fn(async () => {
      resolvePrompt();
      return true;
    });
    const client: HapClient = {
      ...inner,
      async submitAiPrompt() {
        await pendingPromise;
        return inner.submitAiPrompt("ok");
      },
      cancelAiPrompt: cancelSpy,
    };

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const textarea = await screen.findByLabelText("AIへの設計指示");
    await user.type(textarea, "間取りを提案して");
    await user.keyboard("{Enter}");

    const stopBtn = await screen.findByRole("button", { name: "■ 生成を停止" });
    expect(screen.getByText(/間取りを設計中\.\.\. \d+s/)).toBeInTheDocument();
    expect(screen.getByText(/Thinking for \d+s/)).toBeInTheDocument();
    await user.click(stopBtn);
    await waitFor(() => expect(cancelSpy).toHaveBeenCalledTimes(1));
  });

  it("思考の深さ（Low/Medium/High/Extra High）を選択して送信できる", async () => {
    const user = userEvent.setup();
    const inner = createInMemoryMockClient();
    const submitSpy = vi.fn(inner.submitAiPrompt);
    const client: HapClient = {
      ...inner,
      submitAiPrompt: submitSpy,
    };

    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const select = await screen.findByLabelText("思考の深さ");
    expect(select).toHaveValue("medium");
    await user.selectOptions(select, "high");
    expect(select).toHaveValue("high");

    const textarea = screen.getByLabelText("AIへの設計指示");
    await user.type(textarea, "2階建てを提案して");
    await user.keyboard("{Enter}");

    await waitFor(() =>
      expect(submitSpy).toHaveBeenCalledWith(
        "2階建てを提案して",
        "high",
        "default",
        null,
        false,
      ),
    );
  });

  it("面積表示単位の初期値が畳であり、ツールバーから m²・坪 へ切り替えられる", async () => {
    const user = userEvent.setup();
    const client = createInMemoryMockClient();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );

    render(<App client={client} />);
    const unitSelect = await screen.findByLabelText("面積表示単位");
    expect(unitSelect).toHaveValue("tatami");

    // 初期状態では畳表記が表示され、m²/坪へ切替可能
    await user.selectOptions(unitSelect, "m2");
    expect(unitSelect).toHaveValue("m2");
    await user.selectOptions(unitSelect, "tsubo");
    expect(unitSelect).toHaveValue("tsubo");
  });
});
