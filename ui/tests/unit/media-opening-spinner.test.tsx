// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRef, type RefObject } from "react";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import { FileRow } from "../../src/components/FileRow";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import type { OpenedPlayback } from "../../src/features/viewer";
import type { WorkspaceFeedbackEvent, WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";
import { zhCN } from "../../src/locales/zh-CN";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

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

function makePlayback(opts?: {
  openMedia?: (input: { entryId: string; expectedSessionId: string }) => Promise<OpenedPlayback>;
}) {
  let listener: ((event: WorkspaceFeedbackEvent) => void) | null = null;
  const openMedia =
    opts?.openMedia ??
    vi.fn(async ({ entryId }: { entryId: string }) => opened(entryId));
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
    reveal(entryId: string, outcome = "revealed") {
      listener?.({
        kind: "player_window_opened",
        viewerWindowId: "viewer-1",
        workspaceWindowId: "workspace",
        expectedSessionId: "sess-1",
        entryId,
        outcomeCode: outcome,
      } as WorkspaceFeedbackEvent);
    },
  };
}

function Harness({ playback }: { playback: WorkspacePlaybackPort }) {
  const activeSessionIdRef = useRef<string | null>("sess-1") as RefObject<string | null>;
  const mediaFeedback = useWorkspaceFeedback({
    sessionId: "sess-1",
    activeSessionIdRef,
    workspacePlayback: playback,
    drivePort: { list: vi.fn() } as unknown as DrivePort,
    setActivePage: () => undefined,
    onShare: () => undefined,
    onDownload: (_entries: DriveEntry[]) => undefined,
    publishFeedback: () => undefined,
    onSessionChanged: () => undefined,
  });
  const entry = {
    id: "v1",
    name: "clip.mp4",
    kind: "file" as const,
    category: "video" as const,
    sizeLabel: "1 MB",
    modifiedLabel: "今天",
  };
  return (
    <div role="listbox">
      <FileRow
        entry={entry}
        selected={false}
        starredLabel={zhCN.files.starredLabel}
        onSelect={() => undefined}
        onOpen={(item) => {
          void mediaFeedback.openMediaEntry(item.id, false, item.category);
        }}
        onArrowNav={() => undefined}
        opening={mediaFeedback.openingEntryIds.has("v1")}
        openingLabel={zhCN.files.openingLabel}
      />
    </div>
  );
}

const spinner = () => document.querySelector('[data-testid="media-opening-spinner"]');

describe("M8-R98b-2 list opening spinner", () => {
  it("R98b-2 the clicked item shows a spinner until the reveal event", async () => {
    const harness = makePlayback();
    render(<Harness playback={harness.workspacePlayback} />);
    expect(spinner()).toBeNull();

    fireEvent.doubleClick(screen.getByRole("option"));
    await act(async () => {
      await vi.waitFor(() => expect(spinner()).not.toBeNull());
    });
    expect(harness.openMedia).toHaveBeenCalledTimes(1);

    // Open resolved but no host reveal yet: the spinner keeps showing.
    await act(async () => {
      await Promise.resolve();
    });
    expect(spinner()).not.toBeNull();

    // The host reports the player window revealed (outcome via the typed
    // workspace-feedback channel): the spinner goes away.
    act(() => {
      harness.reveal("v1");
    });
    expect(spinner()).toBeNull();
  });

  it("R98b-2 the spinner clears after 8 s without an event", async () => {
    vi.useFakeTimers();
    const harness = makePlayback();
    render(<Harness playback={harness.workspacePlayback} />);

    fireEvent.doubleClick(screen.getByRole("option"));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(spinner()).not.toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(7_999);
    });
    expect(spinner()).not.toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(spinner()).toBeNull();
  });
});
