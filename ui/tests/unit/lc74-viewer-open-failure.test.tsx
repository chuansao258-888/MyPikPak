// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PlaybackBootstrapResult, PlaybackPort } from "../../src/features/viewer";

const lifecycle = vi.hoisted(() => ({
  reopen: undefined as undefined | ((attempt: number, poster?: unknown, name?: unknown) => void),
  reset: undefined as undefined | (() => void),
}));

vi.mock("../../src/ipc/viewerWindowControls", () => ({
  subscribeViewerLifecycleEvents: (
    reopen: (attempt: number, poster?: unknown, name?: unknown) => void,
    reset: () => void,
  ) => {
    lifecycle.reopen = reopen;
    lifecycle.reset = reset;
    return () => undefined;
  },
}));

import { PlayerPage } from "../../src/features/player";
import { classifyViewerFailure } from "../../src/ipc/viewerFailure";
import { ViewerBootstrapShell } from "../../src/ViewerBootstrapShell";

afterEach(cleanup);

/** F3: the window bar stands above the stage of the card, so the stage gets the `1fr` row of the grid. */
function expectBarAboveCard(card: HTMLElement): void {
  const bar = screen.getByRole("banner");
  expect(card.closest(".mp-viewer-root > .mp-viewer-stage")?.previousElementSibling).toBe(bar);
  for (const name of ["最小化窗口", "最大化或还原窗口", "关闭窗口"]) {
    expect(within(bar).getByRole("button", { name })).toBeEnabled();
  }
}

const closeOfCard = () => within(screen.getByRole("alert")).getByRole("button", { name: "关闭窗口" });

function renderPlayer(bootstrap: () => Promise<PlaybackBootstrapResult>, onCloseWindow = vi.fn()) {
  render(
    <ViewerBootstrapShell
      bootstrap={bootstrap}
      port={{} as PlaybackPort}
      onCloseWindow={onCloseWindow}
      kindHint="player"
      initialAttempt={1}
    />,
  );
  return onCloseWindow;
}

describe("LC-74 a player window whose open failed says why", () => {
  it("lc74_warm_reopen_then_failed_open_shows_the_card", async () => {
    const rejects: Array<(error: unknown) => void> = [];
    const bootstrap = vi.fn(
      () => new Promise<PlaybackBootstrapResult>((_resolve, reject) => void rejects.push(reject)),
    );
    const onCloseWindow = renderPlayer(bootstrap);

    act(() => lifecycle.reset?.());
    act(() => lifecycle.reopen?.(2, undefined, "demo.mp4"));
    expect(bootstrap).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();

    await act(async () => rejects[1]!({ code: "unsupported_capability" }));

    const card = screen.getByRole("alert");
    expect(card).toHaveTextContent("无法打开此文件");
    expect(card).toHaveTextContent("播放组件缺失或已损坏，请重新安装 MyPikPak");
    expectBarAboveCard(card);
    fireEvent.click(closeOfCard());
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["unsupported_capability", "无法打开此文件", "播放组件缺失或已损坏，请重新安装 MyPikPak"],
    ["network_failed", "无法打开此文件", "网络连接失败"],
    ["drive_timeout", "无法打开此文件", "网络连接失败"],
    ["playback_open_timeout", "无法打开此文件", "打开超时"],
    ["media_unavailable", "无法打开此文件", "文件不可用或已被删除"],
    ["permission_denied", "无法打开此文件", "服务器拒绝了本次请求"],
    ["auth_expired", "无法打开此文件", "登录已过期，请重新登录"],
    ["rate_limited", "无法打开此文件", "请求过于频繁"],
    ["traffic_quota_reached", "无法打开此文件", "流量"],
    ["window_failed", "无法打开此文件", "请关闭窗口后从列表重新打开"],
    ["stale_session", "查看会话已关闭", "当前登录会话已变更或过期"],
  ])("lc74_code_%s_has_its_text", async (code, title, reason) => {
    renderPlayer(() => Promise.reject({ code }));
    const card = await screen.findByRole("alert");
    expect(card).toHaveTextContent(title);
    expect(card).toHaveTextContent(reason);
    expect(card).not.toHaveTextContent("当前环境无法读取云盘");
    expectBarAboveCard(card);
    expect(closeOfCard()).toBeEnabled();
  });

  it("lc74_f2_escape_closes_the_card", async () => {
    const onCloseWindow = renderPlayer(() => Promise.reject({ code: "network_failed" }));
    await screen.findByRole("alert");
    fireEvent.keyDown(window, { key: "Enter" });
    expect(onCloseWindow).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
  });

  it("lc74_f3_bar_of_the_card_minimises_and_maximises", async () => {
    const minimizeWindow = vi.fn(async () => undefined);
    const toggleMaximizeWindow = vi.fn(async () => undefined);
    render(
      <ViewerBootstrapShell
        bootstrap={() => Promise.reject({ code: "network_failed" })}
        port={{ minimizeWindow, toggleMaximizeWindow } as unknown as PlaybackPort}
        onCloseWindow={() => undefined}
        kindHint="player"
        initialTitle="demo.mp4"
      />,
    );
    await screen.findByRole("alert");
    const bar = within(screen.getByRole("banner"));
    expect(bar.getByRole("heading")).toHaveTextContent("demo.mp4");
    fireEvent.click(bar.getByRole("button", { name: "最小化窗口" }));
    fireEvent.click(bar.getByRole("button", { name: "最大化或还原窗口" }));
    expect(minimizeWindow).toHaveBeenCalledTimes(1);
    expect(toggleMaximizeWindow).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["network_failed", "无法打开此文件", "网络连接失败"],
    ["auth_expired", "无法打开此文件", "请重新登录"],
    ["session_changed", "查看会话已关闭", "当前登录会话已变更或过期"],
  ])("lc74_f7_running_player_ended_by_%s_shows_its_text_and_esc_closes", async (code, title, reason) => {
    const closeWindow = vi.fn(async () => undefined);
    const onClose = vi.fn();
    render(
      <PlayerPage
        port={{ bootstrap: () => Promise.reject({ code }), closeWindow } as unknown as PlaybackPort}
        entryId="entry-1"
        sessionId="session-1"
        classifyFailure={classifyViewerFailure}
        onClose={onClose}
      />,
    );
    const card = await screen.findByRole("alert");
    expect(card).toHaveTextContent(title);
    expect(card).toHaveTextContent(reason);
    expectBarAboveCard(card);
    await act(async () => void fireEvent.keyDown(window, { key: "Escape" }));
    expect(onClose).toHaveBeenCalled();
  });
});
