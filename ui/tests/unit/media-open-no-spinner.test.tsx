// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRef, type RefObject } from "react";
import type { IconName } from "../../src/components";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import { FileCard } from "../../src/components/FileCard";
import { FileRow } from "../../src/components/FileRow";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import type { OpenedPlayback } from "../../src/features/viewer";
import type { WorkspaceFeedbackEvent, WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";
import { zhCN } from "../../src/locales/zh-CN";

afterEach(() => cleanup());

function opened(entryId: string): OpenedPlayback {
  return {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId,
    state: "loading",
    film: {
      items: [{ entryId, name: "clip.mp4", category: "video" }],
      currentIndex: 0,
      truncated: false,
    },
    resumeFromMs: null,
  };
}

function makePlayback() {
  let listener: ((event: WorkspaceFeedbackEvent) => void) | null = null;
  const openMedia = vi.fn(async ({ entryId }: { entryId: string }) => opened(entryId));
  const workspacePlayback: WorkspacePlaybackPort = {
    openMedia,
    openDefaultApp: vi.fn(async () => ({ opened: true })),
    subscribeFeedback: vi.fn((_sid: string, cb: (event: WorkspaceFeedbackEvent) => void) => {
      listener = cb;
      return () => {
        listener = null;
      };
    }),
  };
  return {
    workspacePlayback,
    openMedia,
    emitPlayerWindowOpened(entryId: string) {
      listener?.({
        kind: "player_window_opened",
        viewerWindowId: "viewer-1",
        workspaceWindowId: "workspace",
        expectedSessionId: "sess-1",
        entryId,
        outcomeCode: "revealed",
      } as WorkspaceFeedbackEvent);
    },
  };
}

const videoEntry = {
  id: "v1",
  name: "clip.mp4",
  kind: "file" as const,
  category: "video" as const,
  sizeLabel: "1 MB",
  modifiedLabel: "今天",
};

const spinner = () => document.querySelector('[data-testid="media-opening-spinner"]');

function useFeedbackHarness(playback: WorkspacePlaybackPort, publishFeedback: (message: string, icon?: IconName) => void) {
  const activeSessionIdRef = useRef<string | null>("sess-1") as RefObject<string | null>;
  return useWorkspaceFeedback({
    sessionId: "sess-1",
    activeSessionIdRef,
    workspacePlayback: playback,
    drivePort: { list: vi.fn() } as unknown as DrivePort,
    setActivePage: () => undefined,
    onShare: () => undefined,
    onDownload: (_entries: DriveEntry[]) => undefined,
    publishFeedback,
    onSessionChanged: () => undefined,
  });
}

describe("VWR-B23-1 media open without the list spinner", () => {
  it("openMediaEntry opens once and the hook exposes no openingEntryIds", async () => {
    const harness = makePlayback();
    let returnedKeys: string[] = [];
    function Probe() {
      const mediaFeedback = useFeedbackHarness(harness.workspacePlayback, vi.fn());
      returnedKeys = Object.keys(mediaFeedback);
      return (
        <button onClick={() => { void mediaFeedback.openMediaEntry("v1", false, "video"); }}>
          open
        </button>
      );
    }
    render(<Probe />);
    fireEvent.click(screen.getByText("open"));
    await act(async () => {
      await vi.waitFor(() => expect(harness.openMedia).toHaveBeenCalledTimes(1));
    });
    expect(returnedKeys).not.toContain("openingEntryIds");
  });

  it("FileCard and FileRow for a video entry never render the opening spinner", () => {
    render(
      <>
        <FileCard
          entry={videoEntry}
          selected={false}
          metaText="1 MB"
          starredLabel={zhCN.files.starredLabel}
          onSelect={() => undefined}
          onOpen={() => undefined}
          onArrowNav={() => undefined}
        />
        <div role="listbox">
          <FileRow
            entry={videoEntry}
            selected={false}
            starredLabel={zhCN.files.starredLabel}
            onSelect={() => undefined}
            onOpen={() => undefined}
            onArrowNav={() => undefined}
          />
        </div>
      </>
    );
    expect(screen.getAllByText("clip.mp4").length).toBeGreaterThan(0);
    expect(spinner()).toBeNull();
  });

  it("a player_window_opened event does not throw and publishes no feedback", () => {
    const harness = makePlayback();
    const publishFeedback = vi.fn();
    function Probe() {
      useFeedbackHarness(harness.workspacePlayback, publishFeedback);
      return null;
    }
    render(<Probe />);
    expect(() => {
      act(() => {
        harness.emitPlayerWindowOpened("v1");
      });
    }).not.toThrow();
    expect(publishFeedback).not.toHaveBeenCalled();
  });
});
