import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AiActivityGroup } from "../components/AiActivityGroup";
import { AiChatPanel } from "../panels/AiChatPanel";
import { createDefaultMockViewModel } from "../api/client";
import type { AiActivityItem } from "../api/types";
import { useUiStore } from "../store/uiStore";

describe("Phase 1.5a-2: VS Code風折りたたみ AiActivityGroup UI (T-20-03)", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    useUiStore.setState({
      aiActivitiesBySession: {},
    });
  });

  it("T-20-03: 実行中は Thinking for Xs を表示し、完了時は Thought for Xs に自動折りたたみ、クリックで detail 展開、detail なしは展開ボタン非表示", async () => {
    const user = userEvent.setup();

    const runningItems: AiActivityItem[] = [
      {
        id: "thinking-1",
        kind: "thinking",
        status: "running",
        summary: "Thinking",
      },
    ];
    const { rerender } = render(
      <AiActivityGroup items={runningItems} running={true} elapsedSecs={5} />,
    );
    expect(screen.getByText("Thinking for 5s")).toBeInTheDocument();

    const completedItems: AiActivityItem[] = [
      {
        id: "thinking-1",
        kind: "thinking",
        status: "completed",
        summary: "Thought for 7s",
        detail: "南側採光と家事動線を検討しました。",
        duration_ms: 7000,
      },
      {
        id: "budget-1",
        kind: "tool_call",
        status: "completed",
        summary: "面積バジェットを計算 (1F: 10×8)",
        badge: "Stage 1",
      },
    ];

    rerender(
      <AiActivityGroup items={completedItems} running={true} elapsedSecs={8} />,
    );

    // 完了した思考行はデフォルトで折りたたまれている
    const thoughtBtn = screen.getByRole("button", { name: /Thought for 7s/ });
    expect(thoughtBtn).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.queryByText("南側採光と家事動線を検討しました。"),
    ).not.toBeInTheDocument();

    // クリックで detail が展開される
    await user.click(thoughtBtn);
    expect(thoughtBtn).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getByText("南側採光と家事動線を検討しました。"),
    ).toBeInTheDocument();

    // detail なしの項目はボタン（展開矢印）にならない
    expect(screen.getByText("面積バジェットを計算 (1F: 10×8)")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /面積バジェットを計算/ }),
    ).not.toBeInTheDocument();
  });

  it("T-20-03: 永続化された assistant メッセージの activities は初期折りたたみで、クリック展開できる", async () => {
    const user = userEvent.setup();
    const vm = createDefaultMockViewModel();
    vm.ai_chat_history = [
      {
        id: "msg-a1",
        role: "assistant",
        text: "間取りを提案しました。",
        activities: [
          {
            id: "thinking-1",
            kind: "thinking",
            status: "completed",
            summary: "Thought for 7s",
            detail: "LDKを南向きに配置する方針。",
            duration_ms: 7000,
          },
          {
            id: "compile-1",
            kind: "compile",
            status: "completed",
            summary: "Blueprint をコンパイル",
            badge: "+4部屋 +8壁",
          },
        ],
        timestamp: "11:00",
      },
    ];

    render(
      <AiChatPanel
        viewModel={vm}
        aiBusy={false}
        proposalBusy={false}
        aiError={null}
        onSubmitPrompt={vi.fn()}
        onCancelPrompt={vi.fn()}
        onApproveProposal={vi.fn()}
        onRejectProposal={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const parentBtn = screen.getByRole("button", {
      name: /間取りを設計しました 7s/,
    });
    expect(parentBtn).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("Thought for 7s")).not.toBeInTheDocument();

    await user.click(parentBtn);
    expect(parentBtn).toHaveAttribute("aria-expanded", "true");
    const thoughtBtn = screen.getByRole("button", { name: /Thought for 7s/ });
    await user.click(thoughtBtn);
    expect(
      screen.getByText("LDKを南向きに配置する方針。"),
    ).toBeInTheDocument();
    expect(screen.getByText("Blueprint をコンパイル")).toBeInTheDocument();
    expect(screen.getByText("+4部屋 +8壁")).toBeInTheDocument();
  });
});
