// @vitest-environment jsdom
import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useCollectionMemberships } from "../../src/app/hooks/useCollectionMemberships";
import { useCollectionQuickAdd } from "../../src/app/hooks/useCollectionQuickAdd";
import { collectionRecentKey, readRecentCollections } from "../../src/components";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { useCollections } from "../../src/features/collections/hooks/useCollections";
import { createSyntheticCollections } from "../../preview/scenarios/collections";

// LC-65: the submenu 加入片单 keeps id and name of the lists used last; every tree that is read brings them in line.

const S = { expectedSessionId: "s" };
const ACCOUNT = "recent-account";

beforeEach(() => localStorage.clear());

/** 甲 was renamed and 乙 deleted while nobody told the submenu. */
async function outdated() {
  const { port } = createSyntheticCollections(() => "account", () => null);
  const renamed = await port.create({ ...S, name: "甲" });
  const deleted = await port.create({ ...S, name: "乙" });
  const stored = [deleted, renamed].map((node) => ({ id: node.collectionId, name: node.name }));
  localStorage.setItem(collectionRecentKey(ACCOUNT), JSON.stringify(stored));
  await port.rename({ ...S, collectionId: renamed.collectionId, name: "甲（新）" });
  await port.delete({ ...S, collectionId: deleted.collectionId });
  return { port, renamed: renamed.collectionId, deleted: deleted.collectionId };
}

it.each(["start of the session", "page 片单", "dialog 加入片单"])("LC-65 the recent lists follow the tree: %s", async (reader) => {
  const { port, renamed } = await outdated();
  if (reader === "page 片单") renderHook(() => useCollections(port, "s", ACCOUNT));
  else if (reader === "start of the session") renderHook(() => useCollectionMemberships(port, "s", ACCOUNT));
  else render(<CollectionPickerDialog port={port} sessionId="s" accountKey={ACCOUNT} entryIds={["e"]} onClose={() => {}} />);
  await waitFor(() => expect(readRecentCollections(ACCOUNT)).toEqual([{ id: renamed, name: "甲（新）" }]));
  if (reader === "dialog 加入片单") expect(await screen.findByText("甲（新）")).toBeVisible();
});

it("LC-65 a rename and a deletion on the page reach the open submenu", async () => {
  const { port } = createSyntheticCollections(() => "account", () => null);
  const first = await port.create({ ...S, name: "甲" });
  const second = await port.create({ ...S, name: "乙" });
  const page = renderHook(() => useCollections(port, "s", ACCOUNT));
  const menu = renderHook(() => useCollectionQuickAdd(port, "s", ACCOUNT, vi.fn()));
  const names = () => menu.result.current.recent.map((item) => item.name);
  await act(async () => { await menu.result.current.quickAdd(["e"], first.collectionId); });
  await act(async () => { await menu.result.current.quickAdd(["e"], second.collectionId); });
  expect(names()).toEqual(["乙", "甲"]);

  await act(async () => { await page.result.current.rename(first.collectionId, "甲（新）"); });
  expect(names()).toEqual(["乙", "甲（新）"]);
  await act(async () => { await page.result.current.deleteCollection(second.collectionId); });
  expect(names()).toEqual(["甲（新）"]);
});

it("LC-65 a click on a deleted list removes the entry and says why", async () => {
  const { port, renamed, deleted } = await outdated();
  const setMemberships = vi.spyOn(port, "setMemberships");
  const feedback = vi.fn();
  const { result } = renderHook(() => useCollectionQuickAdd(port, "s", ACCOUNT, feedback));
  await act(async () => { await result.current.quickAdd(["e"], deleted); });
  expect(feedback).toHaveBeenCalledExactlyOnceWith("该片单已被删除。");
  expect(result.current.recent).toEqual([{ id: renamed, name: "甲（新）" }]);
  expect(setMemberships).not.toHaveBeenCalled();
});
