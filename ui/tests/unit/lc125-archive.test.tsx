import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ActiveSessionProvider, FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { ArchivePreviewPage } from "../../src/features/archive/ArchivePreviewPage";
import type { ArchivePort, ExtractStartResult } from "../../src/features/archive/state/types";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeArchivePort(startExtract: ArchivePort["startExtract"]): ArchivePort {
  return {
    listEntries: vi.fn().mockResolvedValue({
      name: "demo.zip",
      encrypted: false,
      usesDefaultDestination: false,
      entries: [{ path: "a.txt", name: "a.txt", isDirectory: false, sizeBytes: 128 }],
      nextCursor: null,
    }),
    issueOperationId: vi.fn().mockResolvedValue("op-1"),
    startExtract,
    getStatus: vi.fn(),
  } as unknown as ArchivePort;
}

describe("LC-125 R5 archive extract steps aside", () => {
  it("lc125_archive_extract_steps_aside", async () => {
    const startDef = deferred<ExtractStartResult>();
    const startExtract = vi.fn().mockReturnValue(startDef.promise);
    const port = makeArchivePort(startExtract);

    render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <ArchivePreviewPage
          sessionId="s1"
          archiveFileId="arc-1"
          archiveName="demo.zip"
          folder={{ id: "f1", name: "下载目录" }}
          port={port}
          canExtract
          onBack={vi.fn()}
          onOpenFolder={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      </FeedbackProvider>,
    );

    const row = await screen.findByText("a.txt");
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: zhCN.archive.extract }));
    const confirmBtn = await screen.findByRole("button", { name: zhCN.archive.confirmExtract });

    await expectStepsAside({
      confirm: () => {
        fireEvent.click(confirmBtn);
        fireEvent.click(confirmBtn);
      },
      expectSteppedAside: () => {
        expect(screen.queryByRole("region", { name: zhCN.archive.confirmTitle })).toBeNull();
        expect(screen.getByText(zhCN.archive.startingTitle)).toBeVisible();
      },
      fail: async () => {
        await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));
        startDef.reject({ code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" });
      },
      expectAfterFailure: () => {
        expect(screen.queryByText(zhCN.archive.startingTitle)).toBeNull();
        expect(screen.getByRole("region", { name: zhCN.archive.confirmTitle })).toBeVisible();
        expect(screen.getByText(/所选内容未解压/)).toBeVisible();
      },
    });
  });

  it("lc125_archive_extract_left_page_sends_app_notice_without_view", async () => {
    const startDef = deferred<ExtractStartResult>();
    const startExtract = vi.fn().mockReturnValue(startDef.promise);
    const port = makeArchivePort(startExtract);

    const { rerender } = render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <ArchivePreviewPage
          sessionId="s1"
          archiveFileId="arc-1"
          archiveName="demo.zip"
          folder={{ id: "f1", name: "下载目录" }}
          port={port}
          canExtract
          onBack={vi.fn()}
          onOpenFolder={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      </FeedbackProvider>,
    );

    fireEvent.click(await screen.findByText("a.txt"));
    fireEvent.click(screen.getByRole("button", { name: zhCN.archive.extract }));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.archive.confirmExtract }));
    await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));

    // User leaves the archive page before startExtract rejects.
    rerender(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );

    await act(async () => {
      startDef.reject({ code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" });
    });

    await waitFor(() => expect(screen.getByText(/没有开始解压「demo\.zip」：.*所选内容未解压/)).toBeVisible());
    expect(screen.queryByText(zhCN.shell.app.view)).toBeNull();
  });

  it("lc125_archive_extract_unknown_stays_on_card", async () => {
    const startDef = deferred<ExtractStartResult>();
    const startExtract = vi.fn().mockReturnValue(startDef.promise);
    const port = makeArchivePort(startExtract);

    render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <ArchivePreviewPage
          sessionId="s1"
          archiveFileId="arc-1"
          archiveName="demo.zip"
          folder={{ id: "f1", name: "下载目录" }}
          port={port}
          canExtract
          onBack={vi.fn()}
          onOpenFolder={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      </FeedbackProvider>,
    );

    fireEvent.click(await screen.findByText("a.txt"));
    fireEvent.click(screen.getByRole("button", { name: zhCN.archive.extract }));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.archive.confirmExtract }));
    await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));

    await act(async () => {
      startDef.reject({ code: "outcome_unknown", messageKey: "drive.outcome_unknown", retry: "reconcile" });
    });

    await waitFor(() => expect(screen.getByText(zhCN.archive.unknownTitle)).toBeVisible());
    expect(screen.queryByRole("region", { name: zhCN.archive.confirmTitle })).toBeNull();
  });

  it("lc125_ft8_extract_unknown_after_leaving_sends_app_notice_without_view", async () => {
    const startDef = deferred<ExtractStartResult>();
    const startExtract = vi.fn().mockReturnValue(startDef.promise);
    const port = makeArchivePort(startExtract);
    const activeSessionIdRef = { current: "s1" as string | null };

    const { rerender } = render(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
          <ArchivePreviewPage
            sessionId="s1"
            archiveFileId="arc-1"
            archiveName="demo.zip"
            folder={{ id: "f1", name: "下载目录" }}
            port={port}
            canExtract
            onBack={vi.fn()}
            onOpenFolder={vi.fn()}
            onSessionChanged={vi.fn()}
          />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );

    fireEvent.click(await screen.findByText("a.txt"));
    fireEvent.click(screen.getByRole("button", { name: zhCN.archive.extract }));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.archive.confirmExtract }));
    await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));

    rerender(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );

    await act(async () => {
      startDef.reject({ code: "outcome_unknown", messageKey: "archive.outcome_unknown", retry: "reconcile" });
    });

    await waitFor(() => expect(screen.getByText("不确定「demo.zip」有没有开始解压：解压提交结果待核对。")).toBeVisible());
    expect(screen.queryByText(zhCN.shell.app.view)).toBeNull();
  });

  it("lc125_ft4_extract_unmounted_after_session_change_publishes_no_notice", async () => {
    const startDef = deferred<ExtractStartResult>();
    const startExtract = vi.fn().mockReturnValue(startDef.promise);
    const port = makeArchivePort(startExtract);
    const activeSessionIdRef = { current: "s1" as string | null };

    const { rerender } = render(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
          <ArchivePreviewPage
            sessionId="s1"
            archiveFileId="arc-1"
            archiveName="demo.zip"
            folder={{ id: "f1", name: "下载目录" }}
            port={port}
            canExtract
            onBack={vi.fn()}
            onOpenFolder={vi.fn()}
            onSessionChanged={vi.fn()}
          />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );

    fireEvent.click(await screen.findByText("a.txt"));
    fireEvent.click(screen.getByRole("button", { name: zhCN.archive.extract }));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.archive.confirmExtract }));
    await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));

    rerender(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );
    activeSessionIdRef.current = "s2";

    await act(async () => {
      startDef.reject({ code: "outcome_unknown", messageKey: "archive.outcome_unknown", retry: "reconcile" });
    });

    expect(screen.queryByText(/demo\.zip/)).toBeNull();
  });
});
