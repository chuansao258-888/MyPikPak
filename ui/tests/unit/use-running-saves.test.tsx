import { act, renderHook } from "@testing-library/react";
import { useRef, type ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FeedbackProvider } from "../../src/components";
import { useFeedbackState } from "../../src/components/feedback/FeedbackProvider";
import { useAppFeedback } from "../../src/app/hooks/useAppFeedback";
import { useRunningSaves } from "../../src/app/hooks/useRunningSaves";
import { useTrashUndo } from "../../src/app/hooks/useTrashUndo";
import type { ClipShareCardPort } from "../../src/features/clipboard";
import type { CloudPort } from "../../src/features/cloud-downloads";
import type { SharePort, ShareSaved } from "../../src/features/shares/state/types";
import type { ClipShareSaveResult } from "../../src/domain/clipboard";

afterEach(() => {
  vi.useRealTimers();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function wrapper({ children }: { children: ReactNode }) {
  return <FeedbackProvider defaultRegion="app" dismissLabel="关闭">{children}</FeedbackProvider>;
}

describe("useRunningSaves (LC-124 R1, R2, R3, R7, R8)", () => {
  it("lc124 starts immediately, prevents double press, queues two successes, and announces", async () => {
    const first = deferred<ClipShareSaveResult>();
    const second = deferred<ClipShareSaveResult>();
    const saveShare = vi.fn()
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const clipSharePort: ClipShareCardPort = {
      openShare: vi.fn(),
      saveShare,
      viewShare: vi.fn(),
    };
    const toasts: { message: string; onDone?: () => void }[] = [];
    const publishToast = vi.fn((message: string) => {
      toasts.push({ message });
      return toasts.length;
    });
    const publishWhenFree = vi.fn((message: string) => {
      toasts.push({ message });
      return toasts.length;
    });
    const withdrawToast = vi.fn();
    const announceSave = vi.fn();

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        clipSharePort,
        publishToast,
        publishWhenFree,
        withdrawToast,
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
        announceSave,
      }),
      { wrapper },
    );

    act(() => {
      result.current.startShareGrantSave({
        grantId: "g1", title: "A", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f1", name: "Folder1" }, stayInShared: false,
      });
      // Double press with same grant starts only one save.
      result.current.startShareGrantSave({
        grantId: "g1", title: "A", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f1", name: "Folder1" }, stayInShared: false,
      });
      result.current.startShareGrantSave({
        grantId: "g2", title: "B", itemCount: 2, sizeBytes: null, passcode: null,
        target: { id: "f2", name: "Folder2" }, stayInShared: false,
      });
    });

    expect(saveShare).toHaveBeenCalledTimes(2);
    expect(result.current.records).toHaveLength(2);
    expect(toasts.map((t) => t.message)).toEqual(["正在保存…", "正在保存…"]);

    await act(async () => {
      first.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "Folder1",
        landedFolder: { id: "f1", name: "Folder1" }, moveFailed: false,
      });
      second.resolve({
        savedCount: 2, failedCount: 0, unknownCount: 0, targetPathLabel: "Folder2",
        landedFolder: { id: "f2", name: "Folder2" }, moveFailed: false,
      });
      await Promise.resolve();
    });

    // Both successes are forwarded to useAppFeedback.publishWhenFree (queue lives there, SR-2).
    expect(publishWhenFree.mock.calls.map((c) => c[0])).toEqual([
      "已保存到「Folder1」",
      "已保存到「Folder2」",
    ]);
    expect(announceSave).toHaveBeenCalledTimes(2);
  });

  it("lc124 turns failure into a lasting inline notice and restores the record with its values", async () => {
    const saveShare = vi.fn().mockRejectedValue({
      code: "drive_space_full", messageKey: "drive.space_full", retry: "manual",
    });
    const clipSharePort: ClipShareCardPort = {
      openShare: vi.fn(),
      saveShare,
      viewShare: vi.fn(),
    };
    const withdrawToast = vi.fn();

    const { result } = renderHook(
      () => {
        const saves = useRunningSaves({
          sessionId: "s1",
          clipSharePort,
          publishToast: () => 42,
          withdrawToast,
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        const feedback = useFeedbackState();
        return { saves, feedback };
      },
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.saves.startShareGrantSave({
        grantId: "g1", title: "夏日旅行", itemCount: 5, sizeBytes: 100, passcode: "abcd",
        target: { id: "f1", name: "旅行" }, stayInShared: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(withdrawToast).toHaveBeenCalledWith(42);
    expect(result.current.feedback.inlineItems).toHaveLength(1);
    expect(result.current.feedback.inlineItems[0]!.action?.label).toBe("查看");
    expect(result.current.feedback.inlineItems[0]!.message).toBe("「夏日旅行」没有保存：云盘空间不足");

    act(() => {
      result.current.saves.restore(key!);
    });
    expect(result.current.saves.activeRecord?.shareInput?.mode).toBe("grant");
    if (result.current.saves.activeRecord?.shareInput?.mode === "grant") {
      expect(result.current.saves.activeRecord.shareInput.title).toBe("夏日旅行");
      expect(result.current.saves.activeRecord.shareInput.passcode).toBe("abcd");
      expect(result.current.saves.activeRecord.shareInput.target.name).toBe("旅行");
    }

    act(() => {
      result.current.saves.closeActiveRecord();
    });
    expect(result.current.saves.records).toHaveLength(0);
    expect(result.current.feedback.inlineItems).toHaveLength(0);
  });

  it("lc124 drops records and ignores late answers when session changes", async () => {
    const d = deferred<ClipShareSaveResult>();
    const clipSharePort: ClipShareCardPort = {
      openShare: vi.fn(),
      saveShare: vi.fn().mockReturnValue(d.promise),
      viewShare: vi.fn(),
    };
    const announceSave = vi.fn();

    const { result, rerender } = renderHook(
      ({ sid }) => useRunningSaves({
        sessionId: sid,
        clipSharePort,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
        announceSave,
      }),
      { initialProps: { sid: "s1" }, wrapper },
    );

    act(() => {
      result.current.startShareGrantSave({
        grantId: "g1", title: "A", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: null, name: "Pack From Shared" }, stayInShared: true,
      });
    });
    expect(result.current.records).toHaveLength(1);

    rerender({ sid: "s2" });
    expect(result.current.records).toHaveLength(0);

    await act(async () => {
      d.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "Pack From Shared",
        landedFolder: { id: null, name: "Pack From Shared" }, moveFailed: false,
      });
      await Promise.resolve();
    });
    expect(announceSave).not.toHaveBeenCalled();
  });

  it("SR-1 runs a second save for the same share after the first, keeps both results, and drops double press", async () => {
    const first = deferred<ShareSaved>();
    const second = deferred<ShareSaved>();
    const save = vi.fn()
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save,
      reconcile: vi.fn(),
    };

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort,
        activeShareCode: "code-1",
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { wrapper },
    );

    act(() => {
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "f1", name: "Folder1" },
      });
      // Exact duplicate (double press) must be dropped.
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "f1", name: "Folder1" },
      });
      // Different items while the first runs must be queued, not lost.
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "f2", name: "Folder2" },
      });
      // Duplicate of the queued order must also be dropped.
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "f2", name: "Folder2" },
      });
    });

    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0]?.[0]).toMatchObject({ itemIds: ["item-a"], targetFolderId: "f1" });

    await act(async () => {
      first.resolve({
        savedCount: 0,
        targetPathLabel: "Folder1",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "failed", code: "drive_space_full" }],
        createdIds: [],
        landedFolder: { id: "f1", name: "Folder1" },
        moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(save).toHaveBeenCalledTimes(2);
    expect(save.mock.calls[1]?.[0]).toMatchObject({ itemIds: ["item-b"], targetFolderId: "f2" });
    expect(save.mock.calls[1]?.[0].requestId).not.toBe(save.mock.calls[0]?.[0].requestId);

    await act(async () => {
      second.resolve({
        savedCount: 0,
        targetPathLabel: "Folder2",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "failed", code: "network_failed" }],
        createdIds: [],
        landedFolder: { id: "f2", name: "Folder2" },
        moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    const record = result.current.sharePageRecordFor("code-1");
    expect(record?.result?.kind).toBe("share");
    if (record?.result?.kind === "share") {
      expect(record.result.results?.map((r) => r.entryId)).toEqual(["item-a", "item-b"]);
    }
  });

  it("SR-1 drops waiting share-page saves on session change", async () => {
    const first = deferred<ShareSaved>();
    const save = vi.fn().mockReturnValue(first.promise);
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save,
      reconcile: vi.fn(),
    };

    const { result, rerender } = renderHook(
      ({ sid }) => useRunningSaves({
        sessionId: sid,
        sharePort,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { initialProps: { sid: "s1" }, wrapper },
    );

    act(() => {
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-a"],
        target: { id: "f1", name: "Folder1" },
      });
      result.current.startSharePageSave({
        shareCode: "code-1",
        passcode: null,
        itemIds: ["item-b"],
        target: { id: "f2", name: "Folder2" },
      });
    });

    rerender({ sid: "s2" });
    await act(async () => {
      first.resolve({
        savedCount: 1,
        targetPathLabel: "Folder1",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["c1"],
        landedFolder: { id: "f1", name: "Folder1" },
        moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(save).toHaveBeenCalledTimes(1);
    expect(result.current.records).toHaveLength(0);
  });

  it("SR-2 with real useAppFeedback keeps undo toast, then shows all three successes even with a fourth start notice", async () => {
    vi.useFakeTimers();
    const d1 = deferred<ClipShareSaveResult>();
    const d2 = deferred<ClipShareSaveResult>();
    const d3 = deferred<ClipShareSaveResult>();
    const d4 = deferred<ClipShareSaveResult>();
    const saveShare = vi.fn()
      .mockReturnValueOnce(d1.promise)
      .mockReturnValueOnce(d2.promise)
      .mockReturnValueOnce(d3.promise)
      .mockReturnValueOnce(d4.promise);
    const clipSharePort: ClipShareCardPort = {
      openShare: vi.fn(),
      saveShare,
      viewShare: vi.fn(),
    };

    const { result } = renderHook(
      () => {
        const fb = useAppFeedback();
        const saves = useRunningSaves({
          sessionId: "s1",
          clipSharePort,
          publishToast: fb.publishFeedback,
          publishWhenFree: fb.publishWhenFree,
          withdrawToast: fb.withdrawAppToast,
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        return { fb, saves };
      },
      { wrapper },
    );

    // An undo toast is currently on screen.
    act(() => {
      result.current.fb.publishFeedback("已删除 1 项", "trash", { label: "撤销", onClick: vi.fn() });
    });
    expect(result.current.fb.appToast?.message).toBe("已删除 1 项");

    // Three saves finish while undo is up.
    await act(async () => {
      result.current.saves.startShareGrantSave({
        grantId: "g1", title: "1", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f1", name: "一" }, stayInShared: false,
      });
      result.current.saves.startShareGrantSave({
        grantId: "g2", title: "2", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f2", name: "二" }, stayInShared: false,
      });
      result.current.saves.startShareGrantSave({
        grantId: "g3", title: "3", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f3", name: "三" }, stayInShared: false,
      });
      // Re-show the undo toast so it is on screen when the three finish.
      result.current.fb.publishFeedback("已删除 1 项", "trash", { label: "撤销", onClick: vi.fn() });
      d1.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "一",
        landedFolder: { id: "f1", name: "一" }, moveFailed: false,
      });
      d2.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "二",
        landedFolder: { id: "f2", name: "二" }, moveFailed: false,
      });
      d3.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "三",
        landedFolder: { id: "f3", name: "三" }, moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    // Undo stays its time.
    expect(result.current.fb.appToast?.message).toBe("已删除 1 项");

    // When undo finishes, success 1 shows.
    act(() => { result.current.fb.dismissAppToast(); });
    expect(result.current.fb.appToast?.message).toBe("已保存到「一」");

    // A start notice of a fourth save arrives after only 300 ms (< 1 s):
    // success 1 must go back to the front of the queue.
    act(() => {
      vi.advanceTimersByTime(300);
      result.current.saves.startShareGrantSave({
        grantId: "g4", title: "4", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f4", name: "四" }, stayInShared: false,
      });
    });
    expect(result.current.fb.appToast?.message).toBe("正在保存…");

    const seen: string[] = [];
    for (let i = 0; i < 4; i += 1) {
      act(() => { result.current.fb.dismissAppToast(); });
      if (result.current.fb.appToast) seen.push(result.current.fb.appToast.message);
    }
    expect(seen).toEqual(["已保存到「一」", "已保存到「二」", "已保存到「三」"]);
  });

  it("SR-6 records and surfaces failure reasons on retryShareMove and reconcileSharePage", async () => {
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn().mockResolvedValue({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-1"],
        landedFolder: { id: null, name: "Pack From Shared" },
        moveFailed: true,
      }),
      reconcile: vi.fn().mockRejectedValue({
        code: "network_failed",
        messageKey: "network.failed",
        retry: "manual",
      }),
    };
    const moveEntries = vi.fn().mockRejectedValue({
      code: "drive_space_full",
      messageKey: "drive.space_full",
      retry: "manual",
    });

    const { result } = renderHook(
      () => {
        const saves = useRunningSaves({
          sessionId: "s1",
          sharePort,
          moveEntries,
          publishToast: () => 1,
          withdrawToast: vi.fn(),
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        const feedback = useFeedbackState();
        return { saves, feedback };
      },
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.saves.startSharePageSave({
        shareCode: "code-move",
        passcode: null,
        itemIds: ["item-a"],
        target: { id: "f1", name: "目标" },
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      await result.current.saves.retryShareMove(key!);
    });
    const afterMoveFail = result.current.saves.sharePageRecordFor("code-move");
    expect(afterMoveFail?.result?.kind).toBe("share");
    if (afterMoveFail?.result?.kind === "share") {
      expect(afterMoveFail.result.errorMessage).toBe("云盘空间不足");
    }

    // Now test reconcileSharePage failure.
    const unknownSharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn().mockResolvedValue({
        savedCount: 0,
        targetPathLabel: "目标",
        results: [{ entryId: "item-u", name: "U.mp4", outcome: "unknown", operationId: "op-u" }],
        createdIds: [],
        landedFolder: null,
        moveFailed: false,
      }),
      reconcile: vi.fn().mockRejectedValue({
        code: "network_failed",
        messageKey: "network.failed",
        retry: "manual",
      }),
    };
    const reconcileHook = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort: unknownSharePort,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { wrapper },
    );
    let uKey: string | null = null;
    await act(async () => {
      uKey = reconcileHook.result.current.startSharePageSave({
        shareCode: "code-u",
        passcode: null,
        itemIds: ["item-u"],
        target: { id: "f1", name: "目标" },
      });
      await Promise.resolve();
      await Promise.resolve();
    });
    await act(async () => {
      await reconcileHook.result.current.reconcileSharePage(uKey!);
    });
    const afterReconcileFail = reconcileHook.result.current.sharePageRecordFor("code-u");
    expect(afterReconcileFail?.result?.kind).toBe("share");
    if (afterReconcileFail?.result?.kind === "share") {
      expect(afterReconcileFail.result.errorMessage).toBe("网络连接失败");
    }
  });

  it("ST-1 first queued share-page order rejected, second saved: failure is still shown and told", async () => {
    const first = deferred<ShareSaved>();
    const second = deferred<ShareSaved>();
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn()
        .mockReturnValueOnce(first.promise)
        .mockReturnValueOnce(second.promise),
      reconcile: vi.fn(),
    };

    const { result } = renderHook(
      () => {
        const saves = useRunningSaves({
          sessionId: "s1",
          sharePort,
          activeShareCode: "code-q",
          publishToast: () => 1,
          withdrawToast: vi.fn(),
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        const feedback = useFeedbackState();
        return { saves, feedback };
      },
      { wrapper },
    );

    act(() => {
      result.current.saves.startSharePageSave({
        shareCode: "code-q",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "f1", name: "Folder1" },
      });
      result.current.saves.startSharePageSave({
        shareCode: "code-q",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "f2", name: "Folder2" },
      });
    });

    await act(async () => {
      first.reject({ code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      second.resolve({
        savedCount: 1,
        targetPathLabel: "Folder2",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "succeeded" }],
        createdIds: ["c-b"],
        landedFolder: { id: "f2", name: "Folder2" },
        moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    const record = result.current.saves.sharePageRecordFor("code-q");
    expect(record?.result?.kind).toBe("share");
    if (record?.result?.kind === "share") {
      expect(record.result.status).toBe("partial");
      expect(record.result.failedCount).toBe(1);
      expect(record.result.savedCount).toBe(1);
      expect(record.result.results?.map((r) => [r.entryId, r.outcome])).toEqual([
        ["item-a", "failed"],
        ["item-b", "succeeded"],
      ]);
    }
  });

  it("ST-2 retryShareMove that succeeds removes the record, tells success, and leaves no notice", async () => {
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn().mockResolvedValue({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-1"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      }),
      reconcile: vi.fn(),
    };
    const moveEntries = vi.fn().mockResolvedValue({
      results: [{ entryId: "created-1", name: "A.mp4", outcome: "succeeded" }],
    });
    const publishWhenFree = vi.fn(() => 2);

    const { result } = renderHook(
      () => {
        const saves = useRunningSaves({
          sessionId: "s1",
          sharePort,
          moveEntries,
          publishToast: () => 1,
          publishWhenFree,
          withdrawToast: vi.fn(),
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        const feedback = useFeedbackState();
        return { saves, feedback };
      },
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.saves.startSharePageSave({
        shareCode: "code-retry-ok",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "f1", name: "目标" },
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current.feedback.inlineItems).toHaveLength(1);

    await act(async () => {
      await result.current.saves.retryShareMove(key!);
    });

    expect(result.current.saves.sharePageRecordFor("code-retry-ok")).toBeNull();
    expect(result.current.feedback.inlineItems).toHaveLength(0);
    expect(publishWhenFree).toHaveBeenCalledWith(
      "已保存到「目标」",
      "check",
      expect.objectContaining({ label: "查看文件夹" }),
    );
  });

  it("ST-3 retries only failed move into its own target folder (not the last saved folder)", async () => {
    const first = deferred<ShareSaved>();
    const second = deferred<ShareSaved>();
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn()
        .mockReturnValueOnce(first.promise)
        .mockReturnValueOnce(second.promise),
      reconcile: vi.fn(),
    };
    const moveEntries = vi.fn().mockResolvedValue({
      results: [{ entryId: "created-a", name: "A.mp4", outcome: "succeeded" }],
    });

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort,
        moveEntries,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { wrapper },
    );

    let key: string | null = null;
    act(() => {
      key = result.current.startSharePageSave({
        shareCode: "code-targets",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "folder-a", name: "FolderA" },
      });
      result.current.startSharePageSave({
        shareCode: "code-targets",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "folder-b", name: "FolderB" },
      });
    });

    await act(async () => {
      first.resolve({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-a"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      second.resolve({
        savedCount: 1,
        targetPathLabel: "FolderB",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "succeeded" }],
        createdIds: ["created-b"],
        landedFolder: { id: "folder-b", name: "FolderB" },
        moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      await result.current.retryShareMove(key!);
    });

    expect(moveEntries).toHaveBeenCalledTimes(1);
    expect(moveEntries).toHaveBeenCalledWith(expect.objectContaining({
      entryIds: ["created-a"],
      targetFolderId: "folder-a",
    }));
  });

  it("ST-3 retries two failed moves into their own separate target folders", async () => {
    const first = deferred<ShareSaved>();
    const second = deferred<ShareSaved>();
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save: vi.fn()
        .mockReturnValueOnce(first.promise)
        .mockReturnValueOnce(second.promise),
      reconcile: vi.fn(),
    };
    const moveEntries = vi.fn()
      .mockResolvedValueOnce({ results: [{ entryId: "created-a", name: "A.mp4", outcome: "succeeded" }] })
      .mockResolvedValueOnce({ results: [{ entryId: "created-b", name: "B.mp4", outcome: "succeeded" }] });

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort,
        moveEntries,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { wrapper },
    );

    let key: string | null = null;
    act(() => {
      key = result.current.startSharePageSave({
        shareCode: "code-targets-2",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "folder-a", name: "FolderA" },
      });
      result.current.startSharePageSave({
        shareCode: "code-targets-2",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "folder-b", name: "FolderB" },
      });
    });

    await act(async () => {
      first.resolve({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-a"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      second.resolve({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "succeeded" }],
        createdIds: ["created-b"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      await result.current.retryShareMove(key!);
    });

    expect(moveEntries).toHaveBeenCalledTimes(2);
    expect(moveEntries).toHaveBeenNthCalledWith(1, expect.objectContaining({
      entryIds: ["created-a"],
      targetFolderId: "folder-a",
    }));
    expect(moveEntries).toHaveBeenNthCalledWith(2, expect.objectContaining({
      entryIds: ["created-b"],
      targetFolderId: "folder-b",
    }));
    expect(result.current.sharePageRecordFor("code-targets-2")).toBeNull();
  });

  it("ST-4 starts queued share-page order even when retryShareMove fails", async () => {
    const moveDeferred = deferred<{ results: { entryId: string; name: string; outcome: "succeeded" }[] }>();
    const save = vi.fn()
      .mockResolvedValueOnce({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-a"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      })
      .mockResolvedValueOnce({
        savedCount: 1,
        targetPathLabel: "FolderB",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "succeeded" }],
        createdIds: ["created-b"],
        landedFolder: { id: "folder-b", name: "FolderB" },
        moveFailed: false,
      });
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save,
      reconcile: vi.fn(),
    };
    const moveEntries = vi.fn().mockReturnValueOnce(moveDeferred.promise);

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort,
        moveEntries,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
      }),
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.startSharePageSave({
        shareCode: "code-q-move",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "folder-a", name: "FolderA" },
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    let retryPromise: Promise<void>;
    act(() => {
      retryPromise = result.current.retryShareMove(key!);
      result.current.startSharePageSave({
        shareCode: "code-q-move",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "folder-b", name: "FolderB" },
      });
    });

    await act(async () => {
      moveDeferred.reject({ code: "network_failed", messageKey: "network.failed", retry: "manual" });
      await retryPromise!;
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(save).toHaveBeenCalledTimes(2);
    expect(save.mock.calls[1]?.[0]).toMatchObject({ itemIds: ["item-b"], targetFolderId: "folder-b" });
  });

  it("ST-5 with real useAppFeedback and useTrashUndo keeps undo when save ends, and hides waiting success during deletion", async () => {
    const saveDeferred = deferred<ClipShareSaveResult>();
    const clipSharePort: ClipShareCardPort = {
      openShare: vi.fn(),
      saveShare: vi.fn().mockReturnValue(saveDeferred.promise),
      viewShare: vi.fn(),
    };
    const restore = vi.fn().mockResolvedValue({
      status: "restored",
      results: [{ entryId: "f1", name: "file1", outcome: "succeeded" }],
    });

    const { result } = renderHook(
      () => {
        const activeSessionIdRef = useRef<string | null>("s1");
        const clearTrashUndoRef = useRef<() => void>(() => undefined);
        const holdRef = useRef(false);
        const onUndoEndedRef = useRef<() => void>(() => undefined);
        const fb = useAppFeedback({
          onBeforePublish: () => clearTrashUndoRef.current(),
          isHeld: () => holdRef.current,
        });
        const trash = useTrashUndo({
          sessionId: "s1",
          activeSessionIdRef,
          trashPort: {
            list: vi.fn(),
            moveToTrash: vi.fn(),
            restore,
            empty: vi.fn(),
            reconcileMutation: vi.fn(),
          },
          announceApp: fb.announceApp,
          clearAppToast: fb.clearAppToast,
          holdRef,
          onUndoEnded: () => onUndoEndedRef.current(),
        });
        clearTrashUndoRef.current = trash.clearTrashUndo;
        onUndoEndedRef.current = fb.resumeToastQueue;
        const saves = useRunningSaves({
          sessionId: "s1",
          clipSharePort,
          publishToast: fb.publishFeedback,
          publishWhenFree: fb.publishWhenFree,
          withdrawToast: fb.withdrawAppToast,
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        return { fb, trash, saves };
      },
      { wrapper },
    );

    // Start save, then delete a file so undo capsule is up.
    act(() => {
      result.current.saves.startShareGrantSave({
        grantId: "g1", title: "A", itemCount: 1, sizeBytes: null, passcode: null,
        target: { id: "f1", name: "Folder1" }, stayInShared: false,
      });
      result.current.trash.handleTrashSucceeded(["f1"], { toast: true });
    });
    expect(result.current.trash.trashUndo?.ids).toEqual(["f1"]);
    expect(result.current.fb.appToast).toBeNull();

    // Save ends while undo is up: undo stays and no appToast appears beside it.
    await act(async () => {
      saveDeferred.resolve({
        savedCount: 1, failedCount: 0, unknownCount: 0, targetPathLabel: "Folder1",
        landedFolder: { id: "f1", name: "Folder1" }, moveFailed: false,
      });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current.trash.trashUndo?.ids).toEqual(["f1"]);
    expect(result.current.fb.appToast).toBeNull();

    // Undo works and when it ends the queued success shows.
    await act(async () => {
      const res = await result.current.trash.handleUndoTrash();
      expect(res.status).toBe("restored");
    });
    expect(result.current.trash.trashUndo).toBeNull();
    expect(result.current.fb.appToast?.message).toBe("已保存到「Folder1」");

    // Deletion while a success waits: only the undo capsule is on screen.
    act(() => {
      result.current.fb.publishWhenFree("第二个保存成功", "check");
      result.current.trash.handleTrashSucceeded(["f2"], { toast: true });
    });
    expect(result.current.trash.trashUndo?.ids).toEqual(["f2"]);
    expect(result.current.fb.appToast).toBeNull();
  });

  it("ST-6 reconcileLink catches rejection and updates lasting notice", async () => {
    const cloudPort = {
      list: vi.fn(),
      createTasks: vi.fn().mockResolvedValue([
        {
          index: 0,
          operationId: "op-0",
          taskId: null,
          errorCode: "outcome_unknown",
          outcome: "outcome_unknown",
          fileName: "a.torrent",
          fileSize: null,
          thumbnailPreviewUrl: null,
        },
      ]),
      reconcileSubmission: vi.fn().mockRejectedValue({
        code: "network_failed",
        messageKey: "network.failed",
        retry: "manual",
      }),
      retry: vi.fn(),
      remove: vi.fn(),
    } as unknown as CloudPort;

    const { result } = renderHook(
      () => {
        const saves = useRunningSaves({
          sessionId: "s1",
          cloudPort,
          publishToast: () => 1,
          withdrawToast: vi.fn(),
          onOpenFolder: vi.fn(),
          onOpenCloudTasks: vi.fn(),
          onContentRevision: vi.fn(),
          onCloudCreated: vi.fn(),
        });
        const feedback = useFeedbackState();
        return { saves, feedback };
      },
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.saves.startLinksSave({
        surface: "cloud-create",
        target: { id: null, name: "默认" },
        lines: [{ index: 0, kind: "magnet", text: "magnet:?xt=urn:btih:123", displayName: "a.torrent" }],
      });
      await Promise.resolve();
      await Promise.resolve();
    });

    await act(async () => {
      await result.current.saves.reconcileLink(key!, result.current.saves.records[0]!.operationIds[0]!);
    });

    expect(result.current.feedback.inlineItems).toHaveLength(1);
    expect(result.current.feedback.inlineItems[0]!.message).toContain("网络连接失败");
  });

  it("ST-7 announceSave only counts what this attempt settled (not retryMove or previous rows)", async () => {
    const save = vi.fn()
      .mockResolvedValueOnce({
        savedCount: 1,
        targetPathLabel: "Pack From Shared",
        results: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
        createdIds: ["created-a"],
        landedFolder: { id: "pack", name: "Pack From Shared" },
        moveFailed: true,
      })
      .mockResolvedValueOnce({
        savedCount: 1,
        targetPathLabel: "Folder1",
        results: [{ entryId: "item-b", name: "B.mp4", outcome: "succeeded" }],
        createdIds: ["created-b"],
        landedFolder: { id: "f1", name: "Folder1" },
        moveFailed: false,
      });
    const sharePort: SharePort = {
      list: vi.fn(),
      create: vi.fn(),
      revoke: vi.fn(),
      copyLink: vi.fn(),
      save,
      reconcile: vi.fn(),
    };
    const moveEntries = vi.fn().mockResolvedValue({
      results: [{ entryId: "created-a", name: "A.mp4", outcome: "succeeded" }],
    });
    const announceSave = vi.fn();

    const { result } = renderHook(
      () => useRunningSaves({
        sessionId: "s1",
        sharePort,
        moveEntries,
        publishToast: () => 1,
        withdrawToast: vi.fn(),
        onOpenFolder: vi.fn(),
        onOpenCloudTasks: vi.fn(),
        onContentRevision: vi.fn(),
        onCloudCreated: vi.fn(),
        announceSave,
      }),
      { wrapper },
    );

    let key: string | null = null;
    await act(async () => {
      key = result.current.startSharePageSave({
        shareCode: "code-ann",
        passcode: null,
        itemIds: ["item-a"],
        itemNames: ["A.mp4"],
        target: { id: "f1", name: "Folder1" },
      });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(announceSave).toHaveBeenCalledTimes(1);
    expect(announceSave).toHaveBeenLastCalledWith({ topic: "share_save", done: 1, failed: 1 });

    // retryShareMove succeeds: must NOT count item-a a second time.
    await act(async () => {
      await result.current.retryShareMove(key!);
    });
    expect(announceSave).toHaveBeenCalledTimes(1);

    // Repeat save with previous row already succeeded: only counts item-b.
    await act(async () => {
      result.current.startSharePageSave({
        shareCode: "code-ann-2",
        passcode: null,
        itemIds: ["item-b"],
        itemNames: ["B.mp4"],
        target: { id: "f1", name: "Folder1" },
        previous: [{ entryId: "item-a", name: "A.mp4", outcome: "succeeded" }],
      });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(announceSave).toHaveBeenCalledTimes(2);
    expect(announceSave).toHaveBeenLastCalledWith({ topic: "share_save", done: 1, failed: 0 });
  });
});
