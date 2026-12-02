import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { drivePort, doc } from "./stage-i-behavior-helpers";

async function setup() {
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === doc.id ? doc : null);
  const a = await fake.port.create({ expectedSessionId: "s", name: "演员" });
  const b = await fake.port.create({ expectedSessionId: "s", name: "系列" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [a.collectionId, b.collectionId], removeCollectionIds: [] });
  return { ...fake, a, b };
}

it("col_1c_tree_navigation_and_media_open", async () => {
  const { port } = await setup(); const open = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenMedia={open} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  expect(open).toHaveBeenCalledWith(doc);
});

it("col_1d_multi_collection_picker_assigns_once", async () => {
  const { port } = await setup(); const write = vi.spyOn(port, "setMemberships");
  render(<CollectionPickerDialog port={port} sessionId="s" entryIds={["new"]} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("checkbox", { name: "演员" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "系列" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() => expect(write).toHaveBeenCalledTimes(1));
  expect(write.mock.calls[0]![0].addCollectionIds).toHaveLength(2);
});

it("col_1e_remove_from_collection_vs_trash_original", async () => {
  const { port, a, b } = await setup(); const trash = vi.fn(); const feedback = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} trashPort={{ list: vi.fn(), moveToTrash: trash }} onPublishFeedback={feedback} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  fireEvent.click(screen.getByRole("button", { name: "移出合集" }));
  await waitFor(() => expect(feedback).toHaveBeenCalled());
  expect(trash).not.toHaveBeenCalled();
  expect(await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId })).toHaveLength(0);
  expect(await port.listItems({ expectedSessionId: "s", collectionId: b.collectionId })).toHaveLength(1);
});

it("col_1f_missing_item_cleanup", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["missing"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  expect(await screen.findByText(/云盘中已不存在/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "清理失效项" }));
  await waitFor(() => expect(screen.queryByText(/云盘中已不存在/)).not.toBeInTheDocument());
});
