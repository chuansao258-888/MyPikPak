import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import defaultWallpaper, { BUILTIN_WALLPAPERS, resolveBuiltinWallpaper } from "../../src/assets/wallpaper";
import { App } from "../../src/app/App";
import { useViewerSession } from "../../src/features/viewer/hooks/useViewerSession";
import type { PlaybackPort } from "../../src/features/viewer";
import type { TransferEvent } from "../../src/features/transfers";
import { drivePort, renderApp, sessionControl, sessionPort } from "./stage-i-behavior-helpers";
import { port as transferPortFixture, snapshot, task } from "./transfer-fixture";

const workspaceRenders = vi.hoisted(() => vi.fn());
vi.mock("../../src/app/WorkspacePages", async (importOriginal) => {
  const React = await import("react");
  const actual = await importOriginal<typeof import("../../src/app/WorkspacePages")>();
  const component = actual.WorkspacePages as unknown as React.MemoExoticComponent<React.FunctionComponent<React.ComponentProps<typeof actual.WorkspacePages>>> & { compare: (prev: React.ComponentProps<typeof actual.WorkspacePages>, next: React.ComponentProps<typeof actual.WorkspacePages>) => boolean };
  return {
    ...actual,
    WorkspacePages: React.memo((props: React.ComponentProps<typeof actual.WorkspacePages>) => {
      workspaceRenders();
      return React.createElement(component.type, props);
    }, component.compare),
  };
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  workspaceRenders.mockClear();
});

it("perf_r9_builtin_wallpapers_resolve_webp_assets", () => {
  expect(defaultWallpaper).toMatch(/\.webp($|\?)/);
  expect(BUILTIN_WALLPAPERS.length).toBeGreaterThanOrEqual(4);
  for (const item of BUILTIN_WALLPAPERS) {
    expect(item.src).toMatch(/\.webp($|\?)/);
    expect(resolveBuiltinWallpaper(item.id)).toBe(item.src);
  }
  expect(resolveBuiltinWallpaper("unknown-id")).toBe(defaultWallpaper);
});

it("perf_r9_transfer_progress_ticks_do_not_rerender_files_page", async () => {
  let receive!: (event: TransferEvent) => void;
  const source = transferPortFixture();
  vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
    receive = onEvent;
    onEvent({ kind: "snapshot", ...snapshot(0, task()) });
    return vi.fn();
  });
  const listSpy = vi.fn(async () => ({
    items: [],
    nextCursor: null,
  }));
  const drive = { ...drivePort({}, []), listDirectory: listSpy };

  const control = sessionControl();
  render(
    <App
      windowLabel="workspace"
      sessionControl={control}
      sessionPort={sessionPort()}
      drivePort={drive}
      canListDrive
      transferPort={source}
      canDownload
    />,
  );
  await act(async () => { await control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } }); });
  await waitFor(() => expect(source.subscribe).toHaveBeenCalled());
  await screen.findByRole("button", { name: "全部文件" });
  await waitFor(() => expect(listSpy).toHaveBeenCalled());
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 250)); });
  vi.useFakeTimers();
  const initialRenders = workspaceRenders.mock.calls.length;
  const initialCalls = listSpy.mock.calls.length;

  // Pump 10 running transfer progress deltas across 2+ seconds while on the files page.
  for (let i = 1; i <= 10; i += 1) {
    act(() => {
      receive({
        kind: "delta",
        sessionId: "session-1",
        revision: i,
        update: { type: "task", task: { ...task(), transferredBytes: 25 + i } },
      });
    });
    act(() => {
      vi.advanceTimersByTime(220);
    });
  }

  expect(workspaceRenders.mock.calls.length).toBe(initialRenders);
  expect(listSpy.mock.calls.length).toBe(initialCalls);
  expect(screen.getByRole("button", { name: "全部文件" })).toHaveAttribute("aria-current", "page");
});


it("perf_r9_viewer_prefetch_triggers_background_decode", async () => {
  const decode = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error("decode failed"));
  const imageInstances: { src: string; decoding: string }[] = [];
  vi.stubGlobal("Image", class {
    src = "";
    decoding = "";
    decode = decode;
    constructor() { imageInstances.push(this); }
  });
  const items = ["one", "two", "three"].map((id) => ({ entryId: id, name: `${id}.jpg`, category: "image" as const }));
  const opened = { playbackId: "pb", windowId: "viewer", generation: 1, entryId: "one", name: "one.jpg", state: "ready" as const, film: { items, currentIndex: 0 } };
  const port: PlaybackPort = {
    open: vi.fn(async () => opened),
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "workspace" as const })),
    subscribeEvents: vi.fn(() => () => {}),
    readImage: vi.fn(async () => ({ blobUrl: "blob:one", width: 10, height: 10 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb", byteSize: 1 })),
    prefetchImage: vi.fn(async ({ entryId }) => ({ blobUrl: `blob:${entryId}`, width: 10, height: 10 })),
  };
  const { result } = renderHook(() => useViewerSession({ port, entryId: "one", sessionId: "session-1" }));
  await waitFor(() => expect(decode).toHaveBeenCalledTimes(2));
  expect(imageInstances.map((image) => image.src).sort()).toEqual(["blob:three", "blob:two"]);
  expect(imageInstances.every((image) => image.decoding === "async")).toBe(true);
  await act(async () => { await Promise.resolve(); });
  expect(result.current.loadStatus).toBe("ready");
});


it("perf_r9_lazy_secondary_pages_render_without_error", async () => {
  const list = vi.fn(async () => ({
    items: [{ id: "old", name: "旧文件", kind: "file" as const, category: "doc" as const, sizeBytes: 1,
      deletedAt: "2026-11-20T00:00:00Z", originalParentId: null, originalPathLabel: "我的云盘", retentionLabel: null }],
    nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1,
  }));
  renderApp({ canListTrash: true, trashPort: { list } });
  fireEvent.click(await screen.findByRole("button", { name: "回收站" }));
  expect(await screen.findByRole("option", { name: /旧文件/ })).toBeInTheDocument();
  expect(list).toHaveBeenCalled();
});
