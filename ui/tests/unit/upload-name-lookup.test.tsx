import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Dialog } from "../../src/components";
import type { NamesTakenLookup } from "../../src/domain/namesTaken";
import type { SearchPort } from "../../src/features/search";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import { drivePort, queuePort, renderApp } from "./stage-i-behavior-helpers";

function searchPort(namesTaken: NamesTakenLookup): SearchPort {
  const status = {
    phase: "not_built" as const, generation: null,
    coverage: { source: "none" as const, completeness: "none" as const, reason: null },
    scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: null,
  };
  return {
    query: async () => ({ items: [], nextCursor: null, coverage: status.coverage }),
    historyList: async () => [],
    historyRemove: async () => [],
    historyClear: async () => [],
    indexStatus: async () => status,
    cancelRebuild: async () => status,
    namesTaken,
  };
}

function candidate(index: number, name = `文件-${index}.pdf`): UploadCandidate {
  return {
    sourceGrantId: `grant-${index}`, kind: "file", displayName: name, relativeDir: "",
    fileCount: 1, totalBytes: 10, emptyDirectoryCount: 0,
  };
}

function uploadPortFor(candidates: UploadCandidate[]): UploadPort {
  return {
    pickUploadSources: vi.fn(async () => ({ cancelled: false, candidates })),
    enqueueUpload: vi.fn(async () => ({
      requestId: "r", acceptedCount: candidates.length, rejectedCount: 0,
      expandedFileCount: candidates.length, emptyDirectoryCount: 0,
      items: candidates.map((item) => ({ candidate: item, uploadId: `up-${item.sourceGrantId}`, errorCode: null, emptyDirectory: false })),
    })),
  };
}

async function openUploadConfirm(uploadPort: UploadPort, namesTaken: NamesTakenLookup) {
  renderApp({ uploadPort, transferPort: queuePort([]), drive: drivePort({}), searchPort: searchPort(namesTaken) });
  fireEvent.click(screen.getByRole("button", { name: /^上传$/ }));
  fireEvent.click(await screen.findByRole("menuitem", { name: /^上传文件$/ }));
  return screen.findByRole("dialog", { name: "确认上传" });
}

describe("NAM-5 upload name lookup", () => {
  it("finds a taken name that is not on the first page through the port", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async (input) => ({
      parentId: input.parentId,
      items: input.items.map((item) => item.name === "远处文件.pdf"
        ? { taken: true, takenBy: "far", suggestedName: "远处文件(1).pdf" }
        : { taken: false, takenBy: null, suggestedName: `${item.name}(1)` }),
    }));
    const uploadPort = uploadPortFor([candidate(1, "远处文件.pdf")]);
    const confirm = await openUploadConfirm(uploadPort, namesTaken);

    fireEvent.click(within(confirm).getByRole("button", { name: "开始上传 1 个文件" }));

    expect(await screen.findByRole("dialog", { name: "存在同名文件" })).toBeVisible();
    expect(screen.getByText("发现已上传的同名文件 远处文件.pdf，您希望如何处理？")).toBeVisible();
    expect(namesTaken).toHaveBeenCalledWith({
      expectedSessionId: "session-1", parentId: null, renameEntryId: null,
      items: [{ name: "远处文件.pdf", kind: "file" }],
    });
    expect(uploadPort.enqueueUpload).not.toHaveBeenCalled();
  });

  it("sends top-level candidates in groups of 500", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async (input) => ({
      parentId: input.parentId,
      items: input.items.map((item) => ({ taken: false, takenBy: null, suggestedName: `${item.name}(1)` })),
    }));
    const candidates = Array.from({ length: 501 }, (_, index) => candidate(index + 1));
    const uploadPort = uploadPortFor(candidates);
    const confirm = await openUploadConfirm(uploadPort, namesTaken);

    fireEvent.click(within(confirm).getByRole("button", { name: "开始上传 501 个文件" }));

    await waitFor(() => expect(namesTaken).toHaveBeenCalledTimes(2));
    expect(namesTaken.mock.calls.map(([input]) => input.items.length)).toEqual([500, 1]);
    expect(screen.queryByRole("dialog", { name: "存在同名文件" })).toBeNull();
    await waitFor(() => expect(uploadPort.enqueueUpload).toHaveBeenCalledTimes(1));
  });
});

describe("LC-4 ending an upload from the name conflict", () => {
  const taken = (names: string[]): NamesTakenLookup => async (input) => ({
    parentId: input.parentId,
    items: input.items.map((item) => ({ taken: names.includes(item.name), takenBy: null, suggestedName: item.name })),
  });

  async function openConflict(uploadPort: UploadPort, names: string[], count: number) {
    const confirm = await openUploadConfirm(uploadPort, taken(names));
    fireEvent.click(within(confirm).getByRole("button", { name: `开始上传 ${count} 个文件` }));
    return screen.findByRole("dialog", { name: "存在同名文件" });
  }

  const uploadButton = () => screen.getByRole("button", { name: /^上传$/ });

  it("取消上传 closes both dialogs, uploads nothing and gives the focus back", async () => {
    const uploadPort = uploadPortFor([candidate(1, "a.pdf"), candidate(2, "b.pdf")]);
    const conflict = await openConflict(uploadPort, ["a.pdf"], 2);
    fireEvent.click(within(conflict).getByRole("button", { name: "取消上传" }));

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(uploadPort.enqueueUpload).not.toHaveBeenCalled();
    expect(uploadButton()).toHaveFocus();
  });

  it("跳过这些文件 with nothing left closes both dialogs, says so in the toast and gives the focus back", async () => {
    const uploadPort = uploadPortFor([candidate(1, "a.pdf")]);
    const conflict = await openConflict(uploadPort, ["a.pdf"], 1);
    fireEvent.click(within(conflict).getByRole("button", { name: "跳过这些文件" }));

    expect(screen.queryByRole("dialog")).toBeNull();
    expect((await screen.findByText("已跳过同名文件，未上传任何内容")).closest(".mp-toast")).toBeVisible();
    expect(uploadPort.enqueueUpload).not.toHaveBeenCalled();
    expect(uploadButton()).toHaveFocus();
  });

  it("跳过这些文件 still uploads the files that are left", async () => {
    const uploadPort = uploadPortFor([candidate(1, "a.pdf"), candidate(2, "b.pdf")]);
    const conflict = await openConflict(uploadPort, ["a.pdf"], 2);
    fireEvent.click(within(conflict).getByRole("button", { name: "跳过这些文件" }));

    await waitFor(() => expect(uploadPort.enqueueUpload).toHaveBeenCalledWith(
      expect.objectContaining({ sourceGrantIds: ["grant-2"] })));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByText("已跳过同名文件，未上传任何内容")).toBeNull();
  });

  it("LC-R4: the focus stays in another modal that is open when the upload ends", async () => {
    const confirm = await openUploadConfirm(uploadPortFor([candidate(1)]), taken([]));
    render(<Dialog open labelledBy="other-title" originElement={null} onClose={vi.fn()}>
      <h2 id="other-title">另一个弹窗</h2><button type="button">留在这里</button>
    </Dialog>);
    const other = screen.getByRole("button", { name: "留在这里" });
    expect(other).toHaveFocus();
    fireEvent.click(within(confirm).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "确认上传" })).toBeNull());
    expect(other).toHaveFocus();
  });

  it("取消 in the confirm dialog gives the focus back too", async () => {
    const confirm = await openUploadConfirm(uploadPortFor([candidate(1)]), taken([]));
    fireEvent.click(within(confirm).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(uploadButton()).toHaveFocus();
  });
});
