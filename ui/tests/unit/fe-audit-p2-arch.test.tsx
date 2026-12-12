import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog, useCursorPagination } from "../../src/components";
import type { DriveEntry } from "../../src/domain/drive";
import { DownloadConfirmDialog } from "../../src/features/transfers";
import { TransferDeleteDialog } from "../../src/features/transfers/dialogs/TransferDeleteDialog";
import { deferred, port, task } from "./transfer-fixture";

afterEach(cleanup);

interface TestPage {
  items: number[];
  nextCursor: string | null;
}

function deferredPage() {
  return deferred<TestPage>();
}

function HookHarness({
  scopeKey = "scope-a",
  loadFirst,
  loadMore,
}: {
  scopeKey?: string;
  loadFirst: () => Promise<TestPage>;
  loadMore: (cursor: string) => Promise<TestPage>;
}) {
  const chain = useCursorPagination({ scopeKey });
  const [items, setItems] = useState<number[]>([]);
  const take = (page: TestPage) => setItems((previous) => [...previous, ...page.items]);
  return (
    <div>
      <output data-testid="cursor">{chain.nextCursor ?? "null"}</output>
      <output data-testid="append">{chain.appendStatus}</output>
      <output data-testid="items">{items.join(",")}</output>
      <button type="button" onClick={() => { void chain.runFirst(loadFirst, { onPage: take }); }}>first</button>
      <button type="button" onClick={() => { void chain.loadMore(loadMore, { onPage: take }); }}>more</button>
      <button type="button" onClick={() => chain.reset()}>reset</button>
    </div>
  );
}

describe("FE-P2-01 unified cursor pagination", () => {
  it("appends pages through the shared cursor chain", async () => {
    const first = vi.fn(async () => ({ items: [1, 2], nextCursor: "c1" }));
    const more = vi.fn(async (cursor: string) => {
      expect(cursor).toBe("c1");
      return { items: [3], nextCursor: null };
    });
    render(<HookHarness loadFirst={first} loadMore={more} />);

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("c1"));
    expect(screen.getByTestId("append")).toHaveTextContent("idle");
    expect(screen.getByTestId("items")).toHaveTextContent("1,2");

    fireEvent.click(screen.getByRole("button", { name: "more" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("null"));
    expect(screen.getByTestId("append")).toHaveTextContent("exhausted");
    expect(screen.getByTestId("items")).toHaveTextContent("1,2,3");
    expect(more).toHaveBeenCalledExactlyOnceWith("c1");
  });

  it("keeps loadMore single-flight while a page is in flight", async () => {
    const first = vi.fn(async () => ({ items: [1], nextCursor: "c1" }));
    const gate = deferredPage();
    const more = vi.fn(() => gate.promise);
    render(<HookHarness loadFirst={first} loadMore={more} />);

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("c1"));
    const button = screen.getByRole("button", { name: "more" });
    fireEvent.click(button);
    fireEvent.click(button);
    expect(more).toHaveBeenCalledOnce();
    expect(screen.getByTestId("append")).toHaveTextContent("loading");

    await act(async () => { gate.resolve({ items: [2], nextCursor: null }); });
    expect(screen.getByTestId("items")).toHaveTextContent("1,2");
    expect(screen.getByTestId("append")).toHaveTextContent("exhausted");
  });

  it("stops when a page repeats a cursor already seen", async () => {
    const first = vi.fn(async () => ({ items: [1], nextCursor: "c1" }));
    const more = vi.fn(async () => ({ items: [2], nextCursor: "c1" }));
    render(<HookHarness loadFirst={first} loadMore={more} />);

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("c1"));
    fireEvent.click(screen.getByRole("button", { name: "more" }));
    await waitFor(() => expect(screen.getByTestId("append")).toHaveTextContent("stopped"));
    expect(screen.getByTestId("cursor")).toHaveTextContent("null");
    expect(screen.getByTestId("items")).toHaveTextContent("1,2");

    fireEvent.click(screen.getByRole("button", { name: "more" }));
    expect(more).toHaveBeenCalledOnce();
  });

  it("ignores completions from a superseded scope", async () => {
    const pending = deferredPage();
    const first = vi.fn(() => pending.promise);
    const more = vi.fn(async () => ({ items: [9], nextCursor: null }));
    const view = render(<HookHarness scopeKey="scope-a" loadFirst={first} loadMore={more} />);

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    view.rerender(<HookHarness scopeKey="scope-b" loadFirst={first} loadMore={more} />);
    await act(async () => { pending.resolve({ items: [1], nextCursor: "stale" }); });

    expect(screen.getByTestId("cursor")).toHaveTextContent("null");
    expect(screen.getByTestId("append")).toHaveTextContent("idle");
    expect(screen.getByTestId("items").textContent).toBe("");
  });

  it("resets cursor, loop guards, and append status cleanly", async () => {
    const first = vi.fn(async () => ({ items: [1], nextCursor: "c1" }));
    const more = vi.fn(async () => ({ items: [2], nextCursor: "c2" }));
    render(<HookHarness loadFirst={first} loadMore={more} />);

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("c1"));
    fireEvent.click(screen.getByRole("button", { name: "more" }));
    await waitFor(() => expect(screen.getByTestId("cursor")).toHaveTextContent("c2"));
    expect(screen.getByTestId("append")).toHaveTextContent("idle");

    fireEvent.click(screen.getByRole("button", { name: "reset" }));
    expect(screen.getByTestId("cursor")).toHaveTextContent("null");
    expect(screen.getByTestId("append")).toHaveTextContent("idle");

    fireEvent.click(screen.getByRole("button", { name: "more" }));
    expect(more).toHaveBeenCalledOnce();
  });
});

describe("FE-P2-02 dialog dismissal contracts", () => {
  function rect(): DOMRect {
    return { x: 0, y: 0, left: 0, top: 0, right: 100, bottom: 100, width: 100, height: 100, toJSON: () => ({}) };
  }

  it("shared Dialog closes on Escape and backdrop but ignores both while pending", () => {
    const pendingClose = vi.fn();
    const pendingView = render(
      <Dialog open labelledBy="p2-pending" pending onClose={pendingClose}>
        <h2 id="p2-pending">标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    const pendingMask = document.querySelector(".mp-dialog-mask")!;
    fireEvent.pointerDown(pendingMask, { button: 0 });
    fireEvent.pointerUp(pendingMask, { button: 0 });
    expect(pendingClose).not.toHaveBeenCalled();
    pendingView.unmount();

    const escapeClose = vi.fn();
    const escapeView = render(
      <Dialog open labelledBy="p2-escape" onClose={escapeClose}>
        <h2 id="p2-escape">标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(escapeClose).toHaveBeenCalledOnce();
    escapeView.unmount();

    const backdropClose = vi.fn();
    render(
      <Dialog open labelledBy="p2-backdrop" onClose={backdropClose}>
        <h2 id="p2-backdrop">标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    const mask = document.querySelector(".mp-dialog-mask")!;
    fireEvent.pointerDown(mask, { button: 0 });
    fireEvent.pointerUp(mask, { button: 0 });
    expect(backdropClose).toHaveBeenCalledOnce();
  });

  const entry: DriveEntry = {
    id: "entry-1", name: "fixture.bin", kind: "file", category: "other", sizeBytes: 100, modifiedAt: null, starred: false,
  };

  it("DownloadConfirmDialog delegates enqueue and keeps Escape/backdrop dismissal during close", async () => {
    const transferPort = port();
    const onClose = vi.fn();
    const onStartDownload = vi.fn();
    render(<DownloadConfirmDialog entries={[entry]} sessionId="session-1" transferPort={transferPort}
      onClose={onClose} onStartDownload={onStartDownload} onSessionChanged={vi.fn()} />);
    await screen.findByText("下载", { exact: true });

    fireEvent.click(screen.getByRole("button", { name: "确认下载" }));
    expect(onStartDownload).toHaveBeenCalledOnce();
    expect(transferPort.enqueueDownload).not.toHaveBeenCalled();

    const dialog = document.querySelector<HTMLDialogElement>("dialog.mp-download-dialog")!;
    dialog.querySelector<HTMLElement>(".mp-dialog-surface")!.getBoundingClientRect = rect;
    fireEvent.keyDown(dialog, { key: "Escape" });
    fireEvent.pointerDown(dialog, { button: 0, clientX: 500, clientY: 500 });
    fireEvent.pointerUp(dialog, { button: 0, clientX: 500, clientY: 500 });
    expect(onClose).toHaveBeenCalledOnce();

    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
  });

  // CON-P-2 supersedes the old "dialog stays open while the cancel request is in flight"
  // contract: confirming now hands the command to the page (optimistic) and closes at once.
  it("TransferDeleteDialog confirming executes once, closes without waiting, and blocks re-close", async () => {
    const onExecute = vi.fn();
    const onClose = vi.fn();
    render(<TransferDeleteDialog tasks={[task()]} onExecute={onExecute} onClose={onClose} />);

    const dialog = document.querySelector<HTMLDialogElement>("dialog.mp-delete-dialog")!;
    dialog.querySelector<HTMLElement>(".mp-dialog-surface")!.getBoundingClientRect = rect;
    const confirm = screen.getByRole("button", { name: "取消这项下载" });
    fireEvent.click(confirm);
    expect(onExecute).toHaveBeenCalledOnce();
    expect(onExecute).toHaveBeenCalledWith([expect.objectContaining({ transferId: "task-1" })], false);
    // CONS-R7: a repeat click while in flight never re-fires the command.
    fireEvent.click(confirm);
    expect(onExecute).toHaveBeenCalledOnce();

    fireEvent.keyDown(dialog, { key: "Escape" });
    fireEvent.pointerDown(dialog, { button: 0, clientX: 500, clientY: 500 });
    fireEvent.pointerUp(dialog, { button: 0, clientX: 500, clientY: 500 });
    expect(onClose).toHaveBeenCalledOnce();
  });
});
