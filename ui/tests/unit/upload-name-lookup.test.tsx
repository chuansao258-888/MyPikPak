import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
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
