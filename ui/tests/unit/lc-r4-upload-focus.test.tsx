import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useUploadFlow } from "../../src/app/hooks/useUploadFlow";

it.each([true, false])("LC-R4 closing upload preserves modal focus when another modal is open (%s)", async (anotherModal) => {
  const opener = document.body.appendChild(document.createElement("button"));
  const dialog = document.body.appendChild(document.createElement("div"));
  const inside = dialog.appendChild(document.createElement("button"));
  const noop = vi.fn();
  const { result } = renderHook(() => useUploadFlow({
    sessionId: "s1", activeSessionIdRef: { current: "s1" }, activePage: "files", currentFilesFolderId: null,
    drivePort: { listDirectory: vi.fn() },
    uploadPort: {
      enqueueUpload: vi.fn(),
      pickUploadSources: vi.fn().mockResolvedValue({ cancelled: false, candidates: [{
        sourceGrantId: "source", kind: "file", displayName: "a.txt",
        relativeDir: "", fileCount: 1, totalBytes: 1, emptyDirectoryCount: 0,
      }] }),
    },
    announceApp: noop, setActivePage: noop, handleSessionChanged: noop, setTransferNotice: noop,
    setQueueKind: noop, setTransferFilter: noop, setTransferEpoch: noop,
  }));

  try {
    opener.focus();
    await act(() => result.current.pickUpload("files"));
    expect(result.current.draft).not.toBeNull();
    if (anotherModal) {
      dialog.setAttribute("role", "dialog");
      dialog.setAttribute("aria-modal", "true");
    }
    inside.focus();
    act(() => result.current.closeUpload());
    expect(anotherModal ? inside : opener).toHaveFocus();
  } finally {
    opener.remove();
    dialog.remove();
  }
});

