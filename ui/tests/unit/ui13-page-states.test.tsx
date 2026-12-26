// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import type { RefObject } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog, EmptyState, ErrorState, LoadingState } from "../../src/components";
import { ArchivePreviewPage, type ArchivePort } from "../../src/features/archive";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import type { DuplicatesPort, DuplicatesResult } from "../../src/domain/duplicates";
import { FilesBody } from "../../src/features/files/components/FilesBody";
import { createInitialFilesState } from "../../src/features/files/state/reducer";
import type { DrivePortError, FilesState } from "../../src/features/files/state/types";
import { SharesPage } from "../../src/features/shares";
import { TransfersPage } from "../../src/features/transfers";
import { sharePort } from "./share-fixture";
import { addStylesheets } from "./stylesheet-helpers";
import { port as transferPort } from "./transfer-fixture";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const never = () => new Promise<never>(() => undefined);
const failure = (messageKey: string) => ({ code: "network_failed", messageKey, retry: "manual" as const });
/** The state on screen and the element that gives it its place. */
const place = () => {
  const regions = document.querySelectorAll(".mp-empty-region");
  expect(regions).toHaveLength(1);
  return { state: regions[0]!.firstElementChild!, holder: regions[0]!.parentElement! };
};
const settle = async (ms = 0) => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); }); };

describe("UI-46 one place for the loading, empty and error state", () => {
  it("puts the three states into the same container", () => {
    for (const [node, className] of [
      [<LoadingState key="l" delayMs={0} />, "mp-loading-state"],
      [<EmptyState key="e" icon="folder" title="空" description="" />, "mp-empty-state"],
      [<ErrorState key="f" title="失败" description="" retryLabel="重试" onRetry={vi.fn()} />, "mp-empty-state"],
    ] as const) {
      const { container, unmount } = render(node);
      const region = container.firstElementChild!;
      expect(region).toHaveClass("mp-empty-region");
      expect(region.childElementCount).toBe(1);
      expect(region.firstElementChild).toHaveClass(className);
      unmount();
    }
  });

  it("keeps the loading line of a later page and the skeleton rows out of the middle", () => {
    const { container, rerender } = render(<LoadingState inline delayMs={0} />);
    expect(container.firstElementChild).toHaveClass("mp-loading-state");
    rerender(<LoadingState variant="skeleton" delayMs={0} />);
    expect(container.firstElementChild).toHaveClass("mp-loading-state--skeleton");
  });

  it("shows the words of a loading state under the spinner only where a page asks for them", () => {
    const { rerender } = render(<LoadingState delayMs={0} label="正在读取分享…" />);
    expect(screen.queryByText("正在读取分享…")).toBeNull();
    rerender(<LoadingState delayMs={0} label="正在读取分享…" showLabel />);
    expect(screen.getByText("正在读取分享…")).toBeVisible();
  });

  it("我的分享: loading, error and empty stand directly in the page canvas, without the head of the table", async () => {
    const list = vi.fn<() => Promise<unknown>>(never);
    const page = () => <SharesPage sessionId="s" port={sharePort({ list: list as never })} contentRevision={0} now={() => new Date("2026-12-25T00:00:00Z")} onSessionChanged={vi.fn()} />;
    const loading = render(page());
    await settle(170);
    expect(place().state).toHaveClass("mp-loading-state");
    expect(place().holder).toHaveClass("mp-page-canvas");
    expect(screen.getByText("正在读取分享…")).toBeVisible();
    loading.unmount();

    list.mockRejectedValueOnce(failure("share.load_failed"));
    const failed = render(page());
    await settle();
    expect(place().holder).toHaveClass("mp-page-canvas");
    // UI-50: the description says something the title does not.
    expect(screen.getByRole("heading", { name: "无法读取分享列表" })).toBeVisible();
    expect(screen.queryByText(/无法读取分享列表，/)).toBeNull();
    failed.unmount();

    list.mockResolvedValueOnce({ items: [], counts: { all: 0, active: 0, expired: 0 }, nextCursor: null });
    render(page());
    await settle();
    expect(screen.getByRole("heading", { name: "暂无分享" })).toBeVisible();
    expect(place().holder).toHaveClass("mp-page-canvas");
    expect(screen.queryByRole("table")).toBeNull();
  });
});

describe("UI-47 one retry", () => {
  const body = (state: Partial<FilesState>) => (
    <FilesBody canList state={{ ...createInitialFilesState("s"), ...state }} collectionItems={[]}
      tailRef={{ current: null } as RefObject<HTMLDivElement | null>}
      onRetryInitial={vi.fn()} onRetryAppend={vi.fn()} onNavigateCrumb={vi.fn()} onSelectEntry={vi.fn()}
      onClearSelection={vi.fn()} onOpenEntry={vi.fn()} onLoadMore={vi.fn()} onContext={vi.fn()} />
  );
  const failed = (patch: Partial<DrivePortError> = {}): Partial<FilesState> => ({
    loadStatus: "error", error: { code: "network_failed", messageKey: "drive.load_failed", retry: "manual", ...patch } as DrivePortError,
  });

  it("全部文件 uses the shared error state; the way back to the root stands beside 重试", () => {
    const { rerender } = render(body({ ...failed(), parentId: "folder" }));
    const state = document.querySelector<HTMLElement>(".mp-error-state")!;
    const buttons = within(state).getAllByRole("button");
    expect(buttons.map((button) => button.textContent)).toEqual(["重试", "返回全部文件"]);
    for (const button of buttons) expect(button).toHaveClass("mp-btn--secondary", "mp-btn--sm");
    expect(state.querySelector("button [data-icon]")).toBeNull();

    rerender(body(failed({ code: "session_changed", retry: "none" })));
    expect(screen.getAllByRole("button").map((button) => button.textContent)).toEqual(["重试"]);
    rerender(body(failed({ retry: "none" })));
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("UI-50 says 此文件夹为空 only for a folder", () => {
    const empty = (patch: Partial<FilesState>) => body({ loadStatus: "empty", ...patch });
    const titles = (patch: Partial<FilesState>) => {
      const { container, unmount } = render(empty(patch));
      const words = [container.querySelector("h2")!.textContent, container.querySelector(".mp-empty-desc")!.textContent];
      unmount();
      return words;
    };
    const query = createInitialFilesState("s").query;
    expect(titles({ parentId: "folder" })[0]).toBe("此文件夹为空");
    expect(titles({ facet: "recent", parentId: "folder" })[0]).toBe("此文件夹为空");
    expect(titles({ facet: "recent" })).toEqual(["暂无最近添加的文件", "新上传或保存的文件会显示在这里。"]);
    expect(titles({ facet: "starred" })).toEqual(["暂无星标文件", "给文件加星标后会显示在这里。"]);
    for (const facet of [null, "recent", "starred"] as const) {
      expect(titles({ facet, query: { ...query, filterCategory: "video" } })).toEqual(["没有符合筛选的文件", "换一个筛选条件试试。"]);
    }
  });

  it("传输: 重试, and the upload tab names the upload", async () => {
    for (const [queueKind, words] of [["download", "下载进度同步失败，请重试。"], ["upload", "上传进度同步失败，请重试。"]] as const) {
      const port = transferPort();
      vi.mocked(port.subscribe).mockImplementation(({ onError }) => {
        onError?.({ code: "transfer_sync_failed", messageKey: "transfer.sync_failed", retry: "manual" });
        return vi.fn();
      });
      const { unmount } = render(<TransfersPage sessionId="session-1" transferPort={port} canUpload queueKind={queueKind}
        onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
      await settle();
      const state = document.querySelector<HTMLElement>(".mp-error-state")!;
      expect(within(state).getByText(words)).toBeVisible();
      expect(within(state).getByRole("button", { name: "重试" })).toBeVisible();
      unmount();
    }
  });
});

describe("UI-48 重复文件", () => {
  const answer = (groups: DuplicatesResult["groups"]): DuplicatesResult => ({ generation: 1, coverage: { files: 1, filesWithHash: 1, building: false }, groups });
  const view = (find: DuplicatesPort["find"]) => render(
    <DuplicatesView port={{ find } as DuplicatesPort} drivePort={{} as React.ComponentProps<typeof DuplicatesView>["drivePort"]}
      sessionId="s" scope={{ kind: "all" }} onBack={vi.fn()} onContentRevision={vi.fn()} />,
  );

  it("a failed first read is the shared error state and no count is claimed", async () => {
    view(vi.fn<DuplicatesPort["find"]>().mockRejectedValue(new Error("x")));
    await settle();
    expect(document.querySelector(".mp-error-state--inline")).toBeNull();
    expect(screen.getByRole("heading", { name: "查找重复文件失败" })).toBeVisible();
    expect(screen.getAllByText(/查找重复文件失败/)).toHaveLength(1);
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
    expect(screen.queryByText(/共 \d+ 组/)).toBeNull();
    expect(place().holder).toHaveClass("mp-duplicates-canvas");
  });

  it("no count before the answer, and none beside the empty state", async () => {
    const waiting = view(vi.fn<DuplicatesPort["find"]>(never));
    await settle(170);
    expect(place().state).toHaveClass("mp-loading-state");
    expect(screen.queryByText(/共 \d+ 组/)).toBeNull();
    waiting.unmount();
    view(vi.fn<DuplicatesPort["find"]>().mockResolvedValue(answer([])));
    await settle();
    expect(place().state).toHaveClass("mp-empty-state");
    expect(screen.queryByText(/共 \d+ 组/)).toBeNull();
  });
});

describe("UI-49 archive preview", () => {
  const archive = (listEntries: ArchivePort["listEntries"]) => render(
    <ArchivePreviewPage sessionId="s" archiveFileId="a" archiveName="配乐参考.zip" port={{ listEntries } as ArchivePort}
      canExtract onBack={vi.fn()} onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} />,
  );

  it("an empty folder claims no loaded items", async () => {
    archive(vi.fn<ArchivePort["listEntries"]>().mockResolvedValue({
      archiveName: "a.zip", encrypted: false, passwordRequired: false, usesDefaultDestination: false, entries: [], nextCursor: null,
    }));
    await settle();
    expect(screen.getByRole("heading", { name: "此目录为空" })).toBeVisible();
    expect(screen.queryByText(/已加载 0 项/)).toBeNull();
    expect(place().holder).toHaveClass("mp-archive-page", "mp-page");
  });

  it("a failed read offers 重试", async () => {
    archive(vi.fn<ArchivePort["listEntries"]>().mockRejectedValue(failure("archive.list_failed")));
    await settle();
    expect(within(document.querySelector<HTMLElement>(".mp-error-state")!).getByRole("button").textContent).toBe("重试");
  });

  it("the page that takes the focus after a dialog closed shows no ring", async () => {
    const shell = (open: boolean) => (
      <main tabIndex={-1}>
        <Dialog open={open} labelledBy="t" onClose={vi.fn()}><h2 id="t">密码</h2><button type="button">确定</button></Dialog>
      </main>
    );
    const { rerender } = render(shell(true));
    await settle(50);
    rerender(shell(false));
    await settle(300);
    expect(document.activeElement?.tagName).toBe("MAIN");
    expect(document.activeElement).toHaveAttribute("data-focus-sink");
  });
});

describe("UI-72 readability plate for states on the bare page background", () => {
  it("ui72_bare_page_states_use_read_plate_without_padding_and_containers_keep_their_look", () => {
    const removeStyles = addStylesheets("components/styles/components/content.css", "components/styles/components/states.css");
    try {
      const bare = render(
        <div className="mp-page">
          <EmptyState icon="folder" title="此文件夹为空" description="拖入文件或新建文件夹。" />
          <ErrorState title="读取失败" description="请稍后重试。" retryLabel="重试" onRetry={vi.fn()} />
          <LoadingState delayMs={0} label="正在读取…" showLabel />
          <EmptyState icon="folder" title="无说明" description="" />
        </div>,
      );
      const titles = bare.container.querySelectorAll<HTMLElement>(".mp-empty-title");
      const descs = bare.container.querySelectorAll<HTMLElement>(".mp-empty-desc");
      const loadingLabel = bare.container.querySelector<HTMLElement>(".mp-loading-state-label")!;
      for (const el of [titles[0]!, descs[0]!, titles[1]!, descs[1]!, loadingLabel]) {
        const style = getComputedStyle(el);
        expect(style.backgroundColor).toContain("255");
        expect(style.borderRadius).toBe("8px");
        expect(style.boxShadow).toContain("4px");
        expect(style.paddingTop).toMatch(/^0(px)?$|^$/);
        expect(style.paddingLeft).toMatch(/^0(px)?$|^$/);
      }
      // Empty description gets no stray plate dot.
      expect(getComputedStyle(descs[2]!).boxShadow).toContain("none");
      expect(getComputedStyle(descs[2]!).boxShadow).not.toContain("4px");
      bare.unmount();

      for (const containerClass of ["mp-dialog-panel", "mp-content-panel", "mp-glass", "mp-glass-panel", "mp-notice-card", "mp-card"]) {
        const wrapped = render(
          <div className={containerClass}>
            <EmptyState icon="folder" title="容器空态" description="保持原样。" />
            <LoadingState delayMs={0} label="容器加载…" showLabel />
          </div>,
        );
        for (const selector of [".mp-empty-title", ".mp-empty-desc", ".mp-loading-state-label"]) {
          const style = getComputedStyle(wrapped.container.querySelector<HTMLElement>(selector)!);
          expect(style.boxShadow, `${containerClass} ${selector}`).toContain("none");
          expect(style.boxShadow, `${containerClass} ${selector}`).not.toContain("4px");
          expect(style.borderRadius, `${containerClass} ${selector}`).toBe("0px");
        }
        wrapped.unmount();
      }
    } finally {
      removeStyles();
    }
  });
});
