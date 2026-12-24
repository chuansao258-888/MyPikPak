import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";

const row = (id: string, name: string, kind: "folder" | "file"): DriveEntry => ({
  id, name, kind, category: kind === "folder" ? "folder" : "doc", sizeBytes: kind === "folder" ? null : 1, modifiedAt: null, starred: false,
});
const items = [row("d1", "目录一", "folder"), row("d2", "目录二", "folder"), row("f1", "文件一.txt", "file"), row("f2", "文件二.txt", "file")];

async function setup() {
  const onFindDuplicates = vi.fn();
  const drivePort: DrivePort = { listDirectory: async () => ({ items, nextCursor: null }), setStarred: vi.fn() };
  render(<FilesPage sessionId="s" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} onFindDuplicates={onFindDuplicates} />);
  await screen.findByRole("option", { name: /目录一/ });
  return onFindDuplicates;
}

function select(names: string[]) {
  names.forEach((name, index) => fireEvent.click(screen.getByRole("option", { name: new RegExp(name) }), { ctrlKey: index > 0 }));
}

const barAction = () => document.querySelector<HTMLElement>(".mp-selection-bar")!.querySelector<HTMLElement>("button[aria-label='查找重复']");

async function menuFor(name: string) {
  fireEvent.contextMenu(screen.getByRole("option", { name: new RegExp(name) }), { clientX: 20, clientY: 20 });
  return screen.findByRole("menu", { name: "条目操作" });
}

it("LC-10 one selected folder opens the folder scope, the same as 在此文件夹中查重", async () => {
  const onFindDuplicates = await setup();
  const scope = { kind: "folder", id: "d1", recursive: true };
  select(["目录一"]);
  fireEvent.click(barAction()!);
  expect(onFindDuplicates).toHaveBeenLastCalledWith(scope);
  fireEvent.click(within(await menuFor("目录一")).getByRole("menuitem", { name: "查找重复" }));
  expect(onFindDuplicates).toHaveBeenLastCalledWith(scope);
  fireEvent.click(within(await menuFor("目录一")).getByRole("menuitem", { name: "在此文件夹中查重" }));
  expect(onFindDuplicates).toHaveBeenLastCalledWith(scope);
  expect(onFindDuplicates).toHaveBeenCalledTimes(3);
});

it("LC-10 several items with a folder among them do not offer the action", async () => {
  await setup();
  for (const names of [["目录一", "文件一"], ["目录一", "目录二"], ["文件一", "目录一", "文件二"]]) {
    select(names);
    expect(barAction(), names.join("+")).toBeNull();
    const menu = await menuFor(names[0]!);
    expect(within(menu).queryByRole("menuitem", { name: "查找重复" }), names.join("+")).toBeNull();
    fireEvent.keyDown(menu, { key: "Escape" });
  }
});

it("LC-10 files only keep the selected-files scope", async () => {
  const onFindDuplicates = await setup();
  select(["文件一", "文件二"]);
  fireEvent.click(barAction()!);
  expect(onFindDuplicates).toHaveBeenCalledWith({ kind: "entries", ids: ["f1", "f2"] });
});
