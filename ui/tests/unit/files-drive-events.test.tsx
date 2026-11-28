import { act, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FilesPage, type DriveChangeEvent, type DriveEntry, type DrivePort } from "../../src/features/files";

const original: DriveEntry = { id: "old", name: "原文件", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false };
const changed: DriveEntry = { id: "new", name: "事件新增文件", kind: "file", category: "doc", sizeBytes: 2, modifiedAt: null, starred: false };

function setup() {
  let receive!: (event: DriveChangeEvent) => void;
  const dispose = vi.fn();
  const listDirectory = vi.fn(async (input) => ({ items: input.localOnly ? [original, changed] : [original], nextCursor: null }));
  const drivePort: DrivePort = {
    listDirectory,
    subscribeChanges: (_input, onEvent) => { receive = onEvent; return dispose; },
  };
  const view = render(<FilesPage sessionId="session" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  return { dispose, listDirectory, receive: (event: DriveChangeEvent) => receive(event), view };
}

it("BRW-B12: matching folder event performs one local-only refresh and keeps selection", async () => {
  const fixture = setup();
  const old = await screen.findByRole("option", { name: /原文件/ });
  old.click();
  act(() => fixture.receive({ accountScope: "account", parents: [null], facets: [] }));
  expect(await screen.findByText("事件新增文件")).toBeInTheDocument();
  expect(fixture.listDirectory).toHaveBeenLastCalledWith(expect.objectContaining({ localOnly: true }));
  expect(old).toHaveAttribute("aria-selected", "true");
});

it("BRW-B12: non-matching events are ignored and unmount unsubscribes", async () => {
  const fixture = setup();
  await screen.findByText("原文件");
  act(() => fixture.receive({ accountScope: "account", parents: ["other"], facets: [] }));
  await waitFor(() => expect(fixture.listDirectory).toHaveBeenCalledTimes(1));
  fixture.view.unmount();
  expect(fixture.dispose).toHaveBeenCalledOnce();
});
