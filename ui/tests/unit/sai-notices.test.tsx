import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import type { WorkspaceFeedbackEvent, WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";

type Action = { label: string; onClick: () => void };

function setup(stopSubtitleRun?: WorkspacePlaybackPort["stopSubtitleRun"]) {
  let emit!: (event: WorkspaceFeedbackEvent) => void;
  const workspacePlayback = {
    openMedia: vi.fn(),
    openDefaultApp: vi.fn(),
    ...(stopSubtitleRun ? { stopSubtitleRun } : {}),
    subscribeFeedback: (_session: string, listener: (event: WorkspaceFeedbackEvent) => void) => {
      emit = listener;
      return () => {};
    },
  } as unknown as WorkspacePlaybackPort;
  const publishFeedback = vi.fn<(message: string, icon?: string, action?: Action) => void>();
  renderHook(() => useWorkspaceFeedback({
    sessionId: "s1",
    activeSessionIdRef: { current: "s1" },
    workspacePlayback,
    drivePort: {} as never,
    setActivePage: vi.fn(),
    onShare: vi.fn(),
    onDownload: vi.fn(),
    publishFeedback,
    onSessionChanged: vi.fn(),
  }));
  const send = (kind: string) => act(() => {
    emit({ kind, expectedSessionId: "s1", workspaceWindowId: "workspace", runId: "run-1", name: "a.mp4" } as unknown as WorkspaceFeedbackEvent);
  });
  return { send, publishFeedback };
}

describe("SAI-R12 notices of a run without a player", () => {
  it("sai_r12_continues_offers_stop_and_stops_that_run", () => {
    const stop = vi.fn(() => new Promise<void>(() => {}));
    const { send, publishFeedback } = setup(stop);
    send("subtitleAiContinues");
    const [message, icon, action] = publishFeedback.mock.calls[0]!;
    expect([message, icon, action?.label]).toEqual(["字幕继续在后台翻译", "info", "停止"]);
    act(() => action!.onClick());
    expect(stop).toHaveBeenCalledWith({ runId: "run-1", expectedSessionId: "s1" });
  });

  it("sai_r12_failed_stop_is_told", async () => {
    const { send, publishFeedback } = setup(vi.fn().mockRejectedValue({ code: "ipc_failed" }));
    send("subtitleAiContinues");
    await act(async () => publishFeedback.mock.calls[0]![2]!.onClick());
    expect(publishFeedback).toHaveBeenLastCalledWith("没能停止，翻译还在继续", "alert");
  });

  it("sai_r12_continues_has_no_action_without_the_backend_command", () => {
    const { send, publishFeedback } = setup();
    send("subtitleAiContinues");
    expect(publishFeedback).toHaveBeenCalledWith("字幕继续在后台翻译", "info", undefined);
  });

  it("sai_r12_done_and_failed_are_told_once", () => {
    const { send, publishFeedback } = setup();
    send("subtitleAiDone");
    send("subtitleAiFailed");
    expect(publishFeedback.mock.calls).toEqual([["字幕已生成", "check"], ["字幕没有生成完", "alert"]]);
  });
});
