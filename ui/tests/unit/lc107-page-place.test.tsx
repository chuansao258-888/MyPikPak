// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { readFileSync } from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useKeptScroll } from "../../src/components/page";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import {
  HistoryPage,
  type HistoryEntry,
  type HistoryPort,
} from "../../src/features/history";
import { SharesPage } from "../../src/features/shares";
import { sharePort } from "./share-fixture";

afterEach(cleanup);

function driveEntries(prefix: string, count: number): DriveEntry[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `${prefix}-${index}`,
    name: `${prefix}-${index}.jpg`,
    kind: "file",
    category: "image",
    sizeBytes: 1_024,
    modifiedAt: "2026-12-28T00:00:00Z",
    starred: false,
  }));
}

function FilesScrollHost({
  active,
  drivePort,
  sessionId = "session-1",
  facet = null,
}: {
  active: boolean;
  drivePort: DrivePort;
  sessionId?: string;
  facet?: "recent" | "starred" | null;
}) {
  return (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <FilesPage
        active={active}
        sessionId={sessionId}
        drivePort={drivePort}
        facet={facet}
        rootResetSignal={0}
        canList
        onSessionChanged={vi.fn()}
      />
    </div>
  );
}

function ScrollHarness({ active, scopeKey }: { active: boolean; scopeKey: string }) {
  const pageRef = useRef<HTMLDivElement>(null);
  useKeptScroll({ active, scopeKey, containerRef: pageRef });
  return (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <div ref={pageRef} />
    </div>
  );
}

async function nextFrame() {
  await act(async () => {
    await new Promise(requestAnimationFrame);
  });
}

describe("LC-107 a page keeps its place", () => {
  it("lc107_files_page_returns_to_its_place", async () => {
    const drivePort: DrivePort = {
      listDirectory: vi.fn().mockResolvedValue({
        items: driveEntries("root", 80),
        nextCursor: null,
      }),
    };
    const view = render(<FilesScrollHost active drivePort={drivePort} />);
    await screen.findByText("root-0.jpg");
    const scroll = screen.getByTestId("content-scroll");
    scroll.scrollTop = 367;
    fireEvent.scroll(scroll);

    view.rerender(<FilesScrollHost active={false} drivePort={drivePort} />);
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(<FilesScrollHost active drivePort={drivePort} />);

    await waitFor(() => expect(scroll.scrollTop).toBe(367));
    await nextFrame();
    expect(scroll.scrollTop).toBe(367);
  });

  it("lc107_a_folder_returns_to_its_place", async () => {
    const travel: DriveEntry = {
      id: "travel",
      name: "旅行照片",
      kind: "folder",
      category: "folder",
      sizeBytes: null,
      modifiedAt: "2026-12-29T00:00:00Z",
      starred: false,
    };
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async ({ parentId }) => ({
        items: parentId === travel.id ? driveEntries("child", 80) : [travel, ...driveEntries("root", 40)],
        nextCursor: null,
      })),
    };
    const view = render(<FilesScrollHost active drivePort={drivePort} />);
    fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行照片/ }));
    await screen.findByText("child-0.jpg");
    await nextFrame();
    const scroll = screen.getByTestId("content-scroll");
    scroll.scrollTop = 284;
    fireEvent.scroll(scroll);

    view.rerender(<FilesScrollHost active={false} drivePort={drivePort} />);
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(<FilesScrollHost active drivePort={drivePort} />);

    await waitFor(() => expect(scroll.scrollTop).toBe(284));
  });

  it("lc107_another_scope_does_not_take_the_place", async () => {
    const view = render(<ScrollHarness active scopeKey="session-1:files:root" />);
    const scroll = screen.getByTestId("content-scroll");
    scroll.scrollTop = 367;
    fireEvent.scroll(scroll);

    view.rerender(<ScrollHarness active={false} scopeKey="session-1:files:root" />);
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(<ScrollHarness active scopeKey="session-1:recent:root" />);
    expect(scroll.scrollTop).toBe(0);

    scroll.scrollTop = 111;
    fireEvent.scroll(scroll);
    view.rerender(<ScrollHarness active={false} scopeKey="session-1:recent:root" />);
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(<ScrollHarness active scopeKey="session-1:files:root" />);
    expect(scroll.scrollTop).toBe(367);
  });

  it("lc107_shares_and_history_use_the_same_hook", async () => {
    const shareRows = Array.from({ length: 30 }, (_, index) => ({
      id: `share-${index}`,
      name: `share-${index}.mp4`,
      status: "active" as const,
      expirationDisplayLabel: "永久有效",
      createdAt: "2026-12-28T00:00:00Z",
      modifiedAt: null,
      sizeBytes: 1_024,
      viewCount: 0,
      saveCount: 0,
      followerCount: 0,
      fileCount: 1,
      entryKind: "file" as const,
    }));
    const sharesPort = sharePort({
      list: vi.fn(async () => ({
        items: shareRows,
        counts: { all: shareRows.length, active: shareRows.length, expired: 0 },
        nextCursor: null,
      })),
    });
    const shares = render(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <SharesPage
          sessionId="session-1"
          port={sharesPort}
          contentRevision={0}
          onSessionChanged={vi.fn()}
          active
        />
      </div>,
    );
    await screen.findByText("share-0.mp4");
    let scroll = screen.getByTestId("content-scroll");
    scroll.scrollTop = 212;
    fireEvent.scroll(scroll);
    shares.rerender(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <SharesPage sessionId="session-1" port={sharesPort} contentRevision={0} onSessionChanged={vi.fn()} active={false} />
      </div>,
    );
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    shares.rerender(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <SharesPage sessionId="session-1" port={sharesPort} contentRevision={0} onSessionChanged={vi.fn()} active />
      </div>,
    );
    expect(scroll.scrollTop).toBe(212);
    shares.unmount();

    const historyRows: HistoryEntry[] = Array.from({ length: 30 }, (_, index) => ({
      entryId: `history-${index}`,
      name: `history-${index}.mp4`,
      category: "video",
      status: "resumable",
      updatedAt: "2026-12-28T00:00:00Z",
      positionMs: 60_000,
      durationMs: 300_000,
    }));
    const historyPort: HistoryPort = {
      list: vi.fn(async () => ({ entries: historyRows, nextCursor: null })),
      issueClearToken: vi.fn(async ({ scope }) => ({ token: "token", affectedCount: 1, scope })),
      clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 1 })),
    };
    const history = render(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <HistoryPage sessionId="session-1" historyPort={historyPort} active />
      </div>,
    );
    await screen.findByText("history-0.mp4");
    scroll = screen.getByTestId("content-scroll");
    scroll.scrollTop = 186;
    fireEvent.scroll(scroll);
    history.rerender(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <HistoryPage sessionId="session-1" historyPort={historyPort} active={false} />
      </div>,
    );
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    history.rerender(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <HistoryPage sessionId="session-1" historyPort={historyPort} active />
      </div>,
    );
    expect(scroll.scrollTop).toBe(186);

    const sources = [
      path.resolve(import.meta.dirname, "../../src/features/shares/SharesPage.tsx"),
      path.resolve(import.meta.dirname, "../../src/features/history/HistoryPage.tsx"),
    ].map((file) => readFileSync(file, "utf8"));
    for (const source of sources) expect(source).toMatch(/\buseKeptScroll\(/);
  });
});
