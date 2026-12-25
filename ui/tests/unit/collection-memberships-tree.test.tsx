// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useCollectionMemberships } from "../../src/app/hooks/useCollectionMemberships";
import type { CollectionEntry } from "../../src/components";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT } from "../../src/components/collectionMembershipEvents";
import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";

// Review UI-B V3: one failed read of the 片单 tree costs one query, not the badges of the session.

const refused = { code: "network_failed", retry: "manual" };
const tree = [{ collectionId: "l1", parentId: null, name: "甲", itemCount: 1, directItemCount: 1, createdAtMs: 1, updatedAtMs: 1 }] as CollectionNode[];
const entry = (id: string) => ({ id, name: id, kind: "file", category: "video", sizeLabel: "", modifiedLabel: "" }) as CollectionEntry;
const settle = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const unhandled = vi.fn();

beforeEach(() => { vi.useFakeTimers(); unhandled.mockClear(); process.on("unhandledRejection", unhandled); });
afterEach(() => { process.off("unhandledRejection", unhandled); vi.useRealTimers(); });

function open(listTree: () => Promise<CollectionNode[]>) {
  const port = {
    listTree: vi.fn(listTree),
    entryMemberships: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, collectionIds: ["l1"] }))),
  };
  const { result } = renderHook(() => useCollectionMemberships(port as unknown as CollectionsPort, "s"));
  return { port, result, show: async (...ids: string[]) => { act(() => result.current.onVisibleEntriesChange(ids.map(entry))); await settle(80); } };
}

it.each(["at the start", "after a change of the lists"])("a tree read that fails %s is made again by the next query", async (when) => {
  let fail = when === "at the start";
  const { port, result, show } = open(async () => { if (fail) throw refused; return tree; });
  await settle();
  if (when === "at the start") {
    await show("a");
  } else {
    await show("a");
    expect(result.current.badges.get("a")?.count).toBe(1);
    fail = true;
    act(() => { window.dispatchEvent(new CustomEvent(COLLECTION_MEMBERSHIP_CHANGED_EVENT)); });
    await settle();
  }
  expect(result.current.badges.size).toBe(0);
  fail = false;
  await show("a", "b");
  // Nothing was stored as "in no list" while the names were missing.
  expect(result.current.badges.get("a")).toEqual({ count: 1, tooltip: expect.stringContaining("甲") });
  expect(result.current.badges.get("b")?.count).toBe(1);
  // One good read is enough for the rest of the session.
  const reads = port.listTree.mock.calls.length;
  await show("a", "b", "c");
  expect(result.current.badges.get("c")?.count).toBe(1);
  expect(port.listTree).toHaveBeenCalledTimes(reads);
});

it("a failed read that nobody waits for is not reported as unhandled", async () => {
  open(async () => { throw refused; });
  await settle();
  vi.useRealTimers();
  await new Promise((resolve) => { setImmediate(resolve); });
  expect(unhandled).not.toHaveBeenCalled();
});
