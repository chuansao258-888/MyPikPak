// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CollectionDeletePreview, CollectionItem, CollectionNode, CollectionsPort, DeletedCollectionSnapshot } from "../../src/domain/collections";
import type { DriveEntry } from "../../src/domain/drive";
import { zhCN } from "../../src/locales/zh-CN";
import { useCollectionDeletion } from "../../src/features/collections/hooks/useCollectionDeletion";
import { useCollectionHighlight } from "../../src/features/collections/hooks/useCollectionHighlight";
import { useResolvedEntries } from "../../src/features/collections/hooks/useResolvedEntries";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const t = zhCN.collections;

function node(id: string, name = id): CollectionNode {
  return { collectionId: id, parentId: null, name, itemCount: 0, directItemCount: 0, createdAtMs: 1, updatedAtMs: 1 };
}

function snapshot(id: string, name = id): DeletedCollectionSnapshot {
  return {
    root: { id, parentId: null, name, createdAt: 1, updatedAt: 1, sortKey: 1024 },
    descendants: [],
    items: [],
  };
}

function entry(id: string): DriveEntry {
  return { id, name: id, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false };
}

describe("QR-S2 collection hooks", () => {
  it("qr_s2_delete_with_and_without_prompt_share_one_path", async () => {
    const previews: Record<string, CollectionDeletePreview> = {
      empty: { descendants: 0, distinctItems: 0 },
      full: { descendants: 1, distinctItems: 1 },
    };

    async function run(mode: "empty" | "full", failing = false) {
      const events: string[] = [];
      const port = {
        deletePreview: vi.fn(async ({ collectionId }: { collectionId: string }) => {
          events.push(`preview:${collectionId}`);
          return previews[collectionId]!;
        }),
        delete: vi.fn(async ({ collectionId }: { collectionId: string }) => {
          events.push(`delete:${collectionId}`);
          if (failing) throw { code: "disk_error" };
          return snapshot(collectionId);
        }),
        restore: vi.fn(async () => null),
      } as unknown as CollectionsPort;
      const setActiveId = vi.fn((id: string | null) => { events.push(`active:${id ?? "null"}`); });
      const setSelected = vi.fn((ids: string[]) => { events.push(`selected:${ids.length}`); });
      const refreshTree = vi.fn(async () => { events.push("refresh"); });
      const setError = vi.fn((message: string) => { events.push(`error:${message}`); });
      const feedback = vi.fn((message: string) => { events.push(`feedback:${message}`); });
      const { result } = renderHook(() => useCollectionDeletion({
        port,
        sessionId: "s",
        accountLabel: "acct",
        tree: [node("empty", "空"), node("full", "有内容")],
        activeId: mode,
        setActiveId,
        refreshTree,
        setSelected,
        setError,
        onPublishFeedback: feedback,
      }));
      let rejectedMessage = "";
      if (mode === "empty") {
        try {
          await act(async () => { await result.current.deleteCollection("empty"); });
        } catch (error) {
          rejectedMessage = error instanceof Error ? error.message : String(error);
        }
      } else {
        let pending!: Promise<void>;
        act(() => { pending = result.current.deleteCollection("full"); });
        pending.catch((error: unknown) => {
          rejectedMessage = error instanceof Error ? error.message : String(error);
        });
        await waitFor(() => expect(result.current.deletePrompt).not.toBeNull());
        events.push("prompt");
        await act(async () => { await result.current.confirmCollectionDelete(); });
        await pending.catch(() => undefined);
      }
      return { events, setError, rejectedMessage };
    }

    const empty = await run("empty");
    const full = await run("full");
    const shared = (events: string[]) => events.filter((event) => !event.startsWith("preview:") && event !== "prompt");
    expect(shared(empty.events)).toEqual(["delete:empty", "active:null", "selected:0", "refresh", `feedback:${t.deleteUndone}`]);
    expect(shared(full.events)).toEqual(["delete:full", "active:null", "selected:0", "refresh", `feedback:${t.deleteUndone}`]);
    expect(empty.rejectedMessage).toBe("");
    expect(full.rejectedMessage).toBe("");

    const emptyFailure = await run("empty", true);
    const fullFailure = await run("full", true);
    expect(emptyFailure.setError).toHaveBeenCalledWith(t.deleteFailed);
    expect(fullFailure.setError).toHaveBeenCalledWith(t.deleteFailed);
    expect(emptyFailure.rejectedMessage).toBe("delete failed");
    expect(fullFailure.rejectedMessage).toBe("delete failed");
  });

  it("qr_s2_undo_is_single_use_and_cleared_on_account_change", async () => {
    const restore = vi.fn(async () => null);
    const port = {
      deletePreview: vi.fn(async () => ({ descendants: 0, distinctItems: 0 })),
      delete: vi.fn(async ({ collectionId }: { collectionId: string }) => snapshot(collectionId)),
      restore,
    } as unknown as CollectionsPort;
    const feedback = vi.fn();
    const options = {
      port,
      sessionId: "s",
      tree: [node("empty", "空")],
      activeId: "empty",
      setActiveId: vi.fn(),
      refreshTree: vi.fn(async () => undefined),
      setSelected: vi.fn(),
      setError: vi.fn(),
      onPublishFeedback: feedback,
    };
    const { result, rerender } = renderHook(
      ({ accountLabel }) => useCollectionDeletion({ ...options, accountLabel }),
      { initialProps: { accountLabel: "acct-a" } },
    );

    await act(async () => { await result.current.deleteCollection("empty"); });
    const firstAction = feedback.mock.calls.at(-1)![2] as { label: string; onClick: () => void };
    expect(firstAction.label).toBe(t.undo);
    await act(async () => { firstAction.onClick(); });
    expect(restore).toHaveBeenCalledTimes(1);
    await act(async () => { firstAction.onClick(); });
    expect(restore).toHaveBeenCalledTimes(1);

    await act(async () => { await result.current.deleteCollection("empty"); });
    const secondAction = feedback.mock.calls.at(-1)![2] as { label: string; onClick: () => void };
    rerender({ accountLabel: "acct-b" });
    await act(async () => { secondAction.onClick(); });
    expect(restore).toHaveBeenCalledTimes(1);
  });

  it("qr_s2_lookup_batches_and_marks_missing", async () => {
    const pending = new Map<string, { resolve: (value: DriveEntry) => void; reject: (error: unknown) => void }>();
    const getEntry = vi.fn(({ entryId }: { entryId: string }) => new Promise<DriveEntry>((resolve, reject) => {
      pending.set(entryId, { resolve, reject });
    }));
    const items: CollectionItem[] = Array.from({ length: 10 }, (_, index) => ({
      entryId: `id-${index}`,
      addedAtMs: index,
      entry: null,
    }));
    const drivePort = { getEntry };
    const { result } = renderHook(() => useResolvedEntries({
      items,
      activeId: "col",
      sessionId: "s",
      accountLabel: "acct",
      drivePort,
      filter: "",
      sortField: "addedAt",
      sortDirection: "desc",
    }));

    await waitFor(() => expect(getEntry).toHaveBeenCalledTimes(8));
    expect([...pending.keys()].sort()).toEqual(["id-0", "id-1", "id-2", "id-3", "id-4", "id-5", "id-6", "id-7"]);
    await act(async () => { await Promise.resolve(); });
    expect(getEntry).toHaveBeenCalledTimes(8);

    await act(async () => {
      pending.get("id-0")!.resolve(entry("id-0"));
      pending.get("id-1")!.reject({ code: "drive_not_found" });
      pending.get("id-2")!.reject({ code: "not_found" });
      for (let index = 3; index < 8; index += 1) pending.get(`id-${index}`)!.resolve(entry(`id-${index}`));
      await Promise.resolve();
    });
    await waitFor(() => expect(getEntry).toHaveBeenCalledTimes(10));
    expect(pending.has("id-8")).toBe(true);
    expect(pending.has("id-9")).toBe(true);

    await act(async () => {
      pending.get("id-8")!.resolve(entry("id-8"));
      pending.get("id-9")!.reject({ code: "network" });
      await Promise.resolve();
    });
    await waitFor(() => expect(result.current.missing.map((item) => item.entryId)).toEqual(["id-1", "id-2"]));
    expect(result.current.unknown.map((item) => item.entryId)).toEqual(["id-9"]);
    expect(result.current.entries.map((item) => item.id)).toEqual([
      "id-0", "id-3", "id-4", "id-5", "id-6", "id-7", "id-8",
    ]);
  });

  it("qr_s2_highlight_timer_is_cleared_on_unmount", () => {
    vi.useFakeTimers();
    const clearSpy = vi.spyOn(window, "clearTimeout");
    const { result, unmount } = renderHook(() => useCollectionHighlight());
    act(() => {
      result.current.flashEntries(["entry-1"]);
      result.current.pulseCount("collection-1");
    });
    expect(result.current.highlightedEntryIds).toEqual(["entry-1"]);
    expect(result.current.countPulseId).toBe("collection-1");
    unmount();
    expect(clearSpy).toHaveBeenCalledTimes(2);
  });
});
