// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import { App } from "../../src/app";
import { WorkspaceDialogs, type WorkspaceDialogsProps } from "../../src/app/WorkspaceDialogs";
import { WorkspacePagesContent } from "../../src/app/WorkspacePages/content";
import type { WorkspacePagesContentState, WorkspacePagesProps } from "../../src/app/WorkspacePages/props";
import { Dialog } from "../../src/components";
import { ExternalSharePage } from "../../src/features/shares";
import type { SharePort } from "../../src/features/shares";
import { useSearchWorkspace } from "../../src/features/search/hooks/useSearchWorkspace";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { file, now, sharePort } from "./share-fixture";
import { port as transferPort } from "./transfer-fixture";
import { drivePort, queuePort, sessionControl, sessionPort } from "./stage-i-behavior-helpers";
import { port as searchPort } from "./search-helpers";

vi.mock("../../src/features/search", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/features/search")>();
  const { createElement } = await import("react");
  return {
    ...actual,
    SearchShell: (props: {
      children?: ReactNode;
      activePage: string;
      onNavigate: (page: string) => void;
      onOpenFolder: (folderId: string | null, folderName?: string | null) => void;
    }) => createElement("div", null,
      createElement("button", { type: "button", onClick: () => props.onNavigate("search") }, "stub-go-search"),
      createElement("button", { type: "button", onClick: () => props.onOpenFolder(null) }, "stub-open-root"),
      createElement("span", null, `stub-page:${props.activePage}`),
      props.children),
  };
});

vi.mock("../../src/features/duplicates", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/features/duplicates")>();
  const { createElement } = await import("react");
  return {
    ...actual,
    DuplicatesView: (props: {
      onOpenFolder?: (entry: { id: string; name: string; parentId: string; parentPath: string }) => void;
    }) => createElement("button", {
      type: "button",
      onClick: () => props.onOpenFolder?.({ id: "dup", name: "dup", parentId: "", parentPath: "" }),
    }, "stub-open-folder"),
  };
});

afterEach(cleanup);

const folderEntry: DriveEntry = {
  id: "folder-a", name: "子文件夹", kind: "folder", category: "folder",
  sizeBytes: null, modifiedAt: null, starred: false,
};

function dialogsProps(page: WorkspaceDialogsProps["activePage"]): WorkspaceDialogsProps {
  return {
    activePage: page,
    sessionId: "session-1",
    accountLabel: "账号",
    now,
    drivePort: {} as DrivePort,
    sharePort: sharePort({ create: vi.fn() }) as unknown as SharePort,
    shareRequest: { sessionId: "session-1", entries: [file], origin: null },
    onCloseShareRequest: vi.fn(),
    onContentRevision: vi.fn(),
    onSessionChanged: vi.fn(),
    canCreateCloud: false,
    canReconcileCloud: false,
    accountSummaryState: { summary: null, loading: false, error: null, reload: vi.fn() },
    preferences: {} as WorkspaceDialogsProps["preferences"],
    upload: { draft: null } as WorkspaceDialogsProps["upload"],
    cloud: { cloudCreateOpen: false } as WorkspaceDialogsProps["cloud"],
    logoutGuard: { logoutConfirm: null } as WorkspaceDialogsProps["logoutGuard"],
    closeGuard: { closeConfirm: null } as WorkspaceDialogsProps["closeGuard"],
    quota: { quotaRequest: null, openQuota: vi.fn(), closeQuota: vi.fn() },
  } as unknown as WorkspaceDialogsProps;
}

function workspaceContentState(overrides: {
  activePage: WorkspacePagesProps["activePage"];
  downloadRequest?: { entries: DriveEntry[] } | null;
  duplicates?: boolean;
  filesNav?: Record<string, unknown>;
  onActivePageChange?: ReturnType<typeof vi.fn>;
}): WorkspacePagesContentState {
  const drive = {
    listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
  } as unknown as DrivePort;
  const filesNav = {
    rootResetSignal: 0,
    filesNavigate: null,
    setRootResetSignal: vi.fn(),
    setFilesNavigate: vi.fn(),
    handleOpenExtractFolder: vi.fn(),
    ...overrides.filesNav,
  };
  const props = {
    activePage: overrides.activePage,
    sessionId: "session-1",
    drivePort: drive,
    canListDrive: false,
    transferPort: overrides.downloadRequest ? transferPort() : undefined,
    canDownload: Boolean(overrides.downloadRequest),
    canUpload: false,
    canCreateCloud: false,
    canListCloud: false,
    canReconcileCloud: false,
    canRemoveCloud: false,
    canListTrash: false,
    canExtractArchive: false,
    tarNameManagedByServer: false,
    contentRevision: 0,
    trashRevision: 0,
    canUndoTrash: false,
    archiveRequest: null,
    duplicatesScope: overrides.duplicates ? { kind: "all" } : null,
    duplicatesPort: overrides.duplicates ? {} : undefined,
    onOpenDuplicates: vi.fn(),
    onBackDuplicates: vi.fn(),
    filesNav,
    transfers: {
      queue: undefined,
      transferNotice: null,
      queueKind: "download",
      transferFilter: undefined,
      transferEpoch: 0,
      downloadRequest: overrides.downloadRequest ?? null,
      setDownloadRequest: vi.fn(),
      handleEnqueued: vi.fn(),
      handleDownload: vi.fn(),
    },
    cloud: { tarTasks: [] },
    upload: {},
    batchRename: { summary: undefined },
    onBatchRename: vi.fn(),
    onActivePageChange: overrides.onActivePageChange ?? vi.fn(),
    onSessionChanged: vi.fn(),
    onContentRevision: vi.fn(),
    onPublishFeedback: vi.fn(),
    onShare: vi.fn(),
    onTrashSucceeded: vi.fn(),
    onUndoTrash: vi.fn(),
    onOpenArchive: vi.fn(),
    onCloseArchive: vi.fn(),
  } as unknown as WorkspacePagesProps;
  return {
    props,
    inFilesGroup: false,
    isSharesActive: false,
    isHistoryActive: false,
    isTrashActive: false,
    mountShares: false,
    mountHistory: false,
    mountTrash: false,
    batchSucceeded: 0,
    batchFailed: 0,
    collectionMemberships: { badges: new Map(), onVisibleEntriesChange: vi.fn() },
    collectionQuickAdd: { recent: [], quickAdd: vi.fn() },
  } as unknown as WorkspacePagesContentState;
}

describe("FE-NAV-01 ShareCreateDialog route gate", () => {
  for (const page of ["recent", "starred", "collections"] as const) {
    it(`mounts the share dialog on ${page}`, () => {
      render(<WorkspaceDialogs {...dialogsProps(page)} />);
      expect(screen.getByRole("dialog", { name: "分享详情" })).toBeInTheDocument();
    });
  }
});

describe("FE-NAV-02 DownloadConfirmDialog route gate", () => {
  it("mounts the download dialog on search", async () => {
    render(<WorkspacePagesContent {...workspaceContentState({
      activePage: "search",
      downloadRequest: { entries: [file] },
    })} />);
    expect(await screen.findByText("下载到 PC")).toBeVisible();
  });
});

it("R17-F2 makes the Files page inert only while hidden", () => {
  const state = workspaceContentState({ activePage: "files" });
  const view = render(<WorkspacePagesContent {...state} inFilesGroup />);
  const files = view.container.querySelector(".mp-files-keepalive");
  expect(files).toBeVisible();
  expect(files).not.toHaveAttribute("inert");
  view.rerender(<WorkspacePagesContent {...state} props={{ ...state.props, activePage: "search" }} />);
  expect(files).not.toBeVisible();
  expect(files).toHaveAttribute("inert");
  expect(files).toHaveAttribute("aria-hidden", "true");
});

describe("FE-NAV-03 upload target folder", () => {
  it("reports the folder FilesPage navigates into", async () => {
    const onCurrentFolderChange = vi.fn();
    render(
      <FilesPageHarness onCurrentFolderChange={onCurrentFolderChange} />,
    );
    fireEvent.doubleClick(await screen.findByRole("option", { name: /子文件夹/ }));
    await waitFor(() => expect(onCurrentFolderChange).toHaveBeenLastCalledWith("folder-a"));
  });

  it("uploads into the current files subfolder instead of root", async () => {
    const getEntry = vi.fn().mockResolvedValue({ name: folderEntry.name });
    const appDrive = drivePort({ getEntry }, [folderEntry]);
    const pickUploadSources = vi.fn().mockResolvedValue({
      cancelled: false,
      candidates: [{ sourceGrantId: "a", kind: "file", displayName: "a.pdf", relativeDir: "", fileCount: 1, totalBytes: 1, emptyDirectoryCount: 0 }],
    });
    const control = sessionControl();
    render(<App
      windowLabel="workspace"
      sessionPort={sessionPort()}
      sessionControl={control}
      drivePort={appDrive}
      transferPort={queuePort([])}
      uploadPort={{ pickUploadSources, enqueueUpload: vi.fn() }}
    />);
    control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号" } });

    const user = userEvent.setup();
    fireEvent.doubleClick(await screen.findByRole("option", { name: /子文件夹/ }));
    await screen.findByRole("button", { name: "返回上一级" });
    await user.click(screen.getByRole("button", { name: /^上传$/ }));
    await user.click(screen.getByRole("menuitem", { name: /^上传文件$/ }));
    await waitFor(() => expect(getEntry).toHaveBeenCalledWith({
      entryId: folderEntry.id, expectedSessionId: "session-1",
    }));
  });
});

// FilesPage directly exercises the folder-reporting callback without the full App graph.
function FilesPageHarness({ onCurrentFolderChange }: { onCurrentFolderChange: (id: string | null) => void }) {
  return <FilesPage
    sessionId="session-1"
    drivePort={drivePort({}, [folderEntry])}
    rootResetSignal={0}
    onSessionChanged={vi.fn()}
    onCurrentFolderChange={onCurrentFolderChange}
  />;
}

describe("FE-NAV-04 ExternalSharePage passcode", () => {
  it("forwards initialPasscode to the initial resolve", async () => {
    const resolve = vi.fn().mockResolvedValue({ status: "ok", snapshot: { items: [] } });
    render(<ExternalSharePage
      shareCode="share-code"
      sessionId="session-1"
      initialPasscode="1234"
      port={{ resolve } as unknown as SharePort}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />);
    await waitFor(() => expect(resolve).toHaveBeenCalledWith({
      shareCode: "share-code", passcode: "1234", expectedSessionId: "session-1",
    }));
  });
});

describe("FE-NAV-05 Dialog keyboard containment", () => {
  it("stops Delete from bubbling to the page", () => {
    const onParentKeyDown = vi.fn();
    render(
      <div onKeyDown={onParentKeyDown}>
        <Dialog open onClose={vi.fn()}>
          <input aria-label="名称" />
          <button type="button">确定</button>
        </Dialog>
      </div>,
    );
    fireEvent.keyDown(screen.getByLabelText("名称"), { key: "Delete" });
    expect(onParentKeyDown).not.toHaveBeenCalled();
  });

  it("wraps Shift+Tab from the dialog panel to the last focusable", () => {
    render(
      <Dialog open onClose={vi.fn()}>
        <button type="button">第一</button>
        <button type="button">最后</button>
      </Dialog>,
    );
    const panel = screen.getByRole("dialog");
    panel.focus();
    fireEvent.keyDown(panel, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "最后" }));
  });

  it("blocks Escape while pending", () => {
    const onClose = vi.fn();
    render(
      <Dialog open pending onClose={onClose}>
        <button type="button">确定</button>
      </Dialog>,
    );
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe("FE-NAV-06 root navigation", () => {
  it("search onOpenFolder(null) switches to files", async () => {
    const control = sessionControl();
    render(<App
      windowLabel="workspace"
      sessionPort={sessionPort()}
      sessionControl={control}
      drivePort={drivePort({}, [folderEntry])}
      transferPort={queuePort([])}
    />);
    control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号" } });

    const user = userEvent.setup();
    await screen.findByText("stub-page:files");
    await user.click(screen.getByRole("button", { name: "stub-go-search" }));
    await screen.findByText("stub-page:search");
    await user.click(screen.getByRole("button", { name: "stub-open-root" }));
    await waitFor(() => expect(screen.getByText("stub-page:files")).toBeInTheDocument());
  });

  it("duplicates onOpenFolder with an empty parent navigates to the files root", () => {
    const setRootResetSignal = vi.fn();
    const onActivePageChange = vi.fn();
    render(<WorkspacePagesContent {...workspaceContentState({
      activePage: "duplicates",
      duplicates: true,
      filesNav: { setRootResetSignal },
      onActivePageChange,
    })} />);
    fireEvent.click(screen.getByRole("button", { name: "stub-open-folder" }));
    expect(setRootResetSignal).toHaveBeenCalledTimes(1);
    expect(onActivePageChange).toHaveBeenCalledWith("files");
  });
});

describe("FE-NAV-08 pending selection scroll", () => {
  it("scrolls a deep-linked selection into view", async () => {
    const scrollIntoView = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrollIntoView;
    const listed: DriveEntry = {
      id: "file-a", name: "a.txt", kind: "file", category: "doc",
      sizeBytes: 1, modifiedAt: null, starred: false,
    };
    try {
      render(<FilesPage
        sessionId="session-1"
        drivePort={drivePort({}, [listed])}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        navigateRequest={{ token: 1, path: [{ id: null, name: "全部文件" }], selectEntryId: listed.id }}
        onNavigateConsumed={vi.fn()}
      />);
      await waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
      expect(document.querySelector(`[data-entry-id="${listed.id}"]`)).not.toBeNull();
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });
});

describe("FE-NAV-08 search modal guard and external share return", () => {
  // The workspace eagerly reads index status/history; keep those pending so the
  // assertions never race an async state update.
  const idleSearchPort = () => searchPort({
    indexStatus: vi.fn(() => new Promise<never>(() => {})),
    historyList: vi.fn(() => new Promise<never>(() => {})),
  });

  it("ignores Ctrl+F while a modal is open", () => {
    const { result } = renderHook(() => useSearchWorkspace({
      activePage: "files",
      onNavigate: vi.fn(),
      onOpenFolder: vi.fn(),
      searchPort: idleSearchPort(),
      sessionId: "session-1",
    }));
    const modal = document.createElement("div");
    modal.setAttribute("aria-modal", "true");
    document.body.appendChild(modal);
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect(result.current.overlayOpen).toBe(false);
    modal.remove();
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    expect(result.current.overlayOpen).toBe(true);
  });

  it("returns to the originating page after an external share", () => {
    const onNavigate = vi.fn();
    const { result } = renderHook(() => useSearchWorkspace({
      activePage: "recent",
      onNavigate,
      onOpenFolder: vi.fn(),
      searchPort: idleSearchPort(),
      sessionId: "session-1",
    }));
    act(() => result.current.acceptShareCode("code", null));
    expect(onNavigate).toHaveBeenLastCalledWith("external");
    act(() => result.current.closeExternalShare());
    expect(onNavigate).toHaveBeenLastCalledWith("recent");
  });

  it("falls back to files when returning from an already-external page", () => {
    const onNavigate = vi.fn();
    const { result } = renderHook(() => useSearchWorkspace({
      activePage: "external",
      onNavigate,
      onOpenFolder: vi.fn(),
      searchPort: idleSearchPort(),
      sessionId: "session-1",
    }));
    act(() => result.current.acceptShareCode("code", null));
    act(() => result.current.closeExternalShare());
    expect(onNavigate).toHaveBeenLastCalledWith("files");
  });
});