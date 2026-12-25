import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT, dispatchCollectionMembershipChanged } from "../../src/components/collectionMembershipEvents";
import { useCollectionMemberships } from "../../src/app/hooks/useCollectionMemberships";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { doc, drivePort } from "./stage-i-behavior-helpers";

async function setup() {
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === doc.id ? doc : null);
  const collection = await fake.port.create({ expectedSessionId: "refresh", name: "Refresh target" });
  await fake.port.setMemberships({ expectedSessionId: "refresh", entryIds: [doc.id], addCollectionIds: [collection.collectionId], removeCollectionIds: [] });
  return { ...fake, collection };
}

async function renderActiveCollection(onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void = () => {}) {
  const fake = await setup();
  const listTree = vi.spyOn(fake.port, "listTree");
  const listItems = vi.spyOn(fake.port, "listItems");
  render(<CollectionsPage port={fake.port} sessionId="refresh" drivePort={drivePort()} onPublishFeedback={onPublishFeedback} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).findByRole("button", { name: "Refresh target" }));
  await waitFor(() => expect(listItems).toHaveBeenCalled());
  return { ...fake, listTree, listItems };
}

it("LC-20 a collection search starts at the top of the stage", async () => {
  await renderActiveCollection();
  await screen.findByRole("option", { name: new RegExp(doc.name) });
  const stage = document.querySelector<HTMLElement>(".mp-collections-content")!;
  const field = within(stage).getByRole("textbox");
  stage.scrollTop = 300;
  fireEvent.change(field, { target: { value: "新查询" } });
  expect(stage.scrollTop).toBe(0);
});

it("COL-4-R1 remove and undo each refresh the tree once", async () => {
  const feedback = vi.fn();
  const { listTree } = await renderActiveCollection(feedback);
  const entry = await screen.findByRole("option", { name: new RegExp(doc.name) });
  fireEvent.click(entry);
  const baseline = listTree.mock.calls.length;

  fireEvent.click(screen.getByRole("button", { name: "移出片单" }));
  await waitFor(() => expect(listTree).toHaveBeenCalledTimes(baseline + 1));
  const undo = feedback.mock.calls.at(-1)?.[2] as { label: string; onClick: () => void };
  expect(undo.label).toBe("撤销");

  act(() => undo.onClick());
  await waitFor(() => expect(listTree).toHaveBeenCalledTimes(baseline + 2));
});

it("COL-4-R1 sidebar membership drop refreshes the tree once", async () => {
  const fake = await setup();
  const listTree = vi.spyOn(fake.port, "listTree");
  render(<CollectionsPage port={fake.port} sessionId="refresh" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  const target = await screen.findByRole("treeitem", { name: "Refresh target" });
  const treeName = target.querySelector<HTMLButtonElement>(".mp-collection-tree-name")!;
  const baseline = listTree.mock.calls.length;
  const dataTransfer = {
    types: ["application/x-mypikpak-collection"],
    getData: () => JSON.stringify({ kind: "entries", entryIds: [doc.id] }),
  } as unknown as DataTransfer;

  fireEvent.drop(treeName, { dataTransfer });

  await waitFor(() => expect(listTree).toHaveBeenCalledTimes(baseline + 1));
});

it("COL-4-R1 coalesces three external membership events into one frame refresh", async () => {
  const { listTree, listItems } = await renderActiveCollection();
  const treeCalls = listTree.mock.calls.length;
  const itemCalls = listItems.mock.calls.length;
  const callbacks: FrameRequestCallback[] = [];
  const frame = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
    callbacks.push(callback);
    return callbacks.length;
  });

  act(() => {
    for (let index = 0; index < 3; index += 1) dispatchCollectionMembershipChanged();
  });
  expect(frame).toHaveBeenCalledTimes(1);
  await act(async () => { callbacks[0]?.(16); });

  await waitFor(() => {
    expect(listTree).toHaveBeenCalledTimes(treeCalls + 1);
    expect(listItems.mock.calls.length).toBeGreaterThan(itemCalls);
  });
  expect(listTree).toHaveBeenCalledTimes(treeCalls + 1);
  frame.mockRestore();
});

it("COL-4-R1 Files badges refresh for a collections-page event", async () => {
  const { port, collection } = await setup();
  const listTree = vi.spyOn(port, "listTree");
  const entryMemberships = vi.spyOn(port, "entryMemberships");
  const { result } = renderHook(() => useCollectionMemberships(port, "refresh"));
  act(() => result.current.onVisibleEntriesChange([{ id: doc.id, name: doc.name, kind: doc.kind, category: doc.category, sizeLabel: "1 B", modifiedLabel: "" }]));
  await waitFor(() => expect(result.current.badges.get(doc.id)?.count).toBe(1));
  const treeCalls = listTree.mock.calls.length;
  const membershipCalls = entryMemberships.mock.calls.length;

  act(() => window.dispatchEvent(new CustomEvent(COLLECTION_MEMBERSHIP_CHANGED_EVENT, { detail: { source: "collections-page" } })));

  await waitFor(() => {
    expect(listTree).toHaveBeenCalledTimes(treeCalls + 1);
    expect(entryMemberships).toHaveBeenCalledTimes(membershipCalls + 1);
  });
  expect(result.current.badges.get(doc.id)?.tooltip).toContain(collection.name);
});
