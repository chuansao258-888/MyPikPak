import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BatchConfirmDialog } from "../../src/components/BatchConfirmDialog";
import { CloudTasksPage } from "../../src/features/cloud-downloads";
import type { CloudPage, CloudPort, CloudTask } from "../../src/features/cloud-downloads";
import { TrashConfirmDialog } from "../../src/features/trash/dialogs/TrashConfirmDialog";
import { TransferDeleteDialog } from "../../src/features/transfers/dialogs/TransferDeleteDialog";
import { HistoryClearDialog } from "../../src/features/history/dialogs/HistoryClearDialog";
import { HistoryDeleteDialog } from "../../src/features/history/dialogs/HistoryDeleteDialog";
import { BubbleConfirm } from "../../src/features/floating-bubble/components/BubbleConfirm";
import { SearchOverlay } from "../../src/features/search/components/SearchOverlay";
import type { ConfirmState } from "../../src/features/trash/state/types";
import type { ClearConfirmState, DeleteConfirmState } from "../../src/features/history/hooks/useHistory";
import type { TransferTask } from "../../src/features/transfers/state/types";
import { task as transferTask } from "./transfer-fixture";

// CONS-R13: every T4 destructive confirm button = secondary + mp-btn--danger-tint,
// never solid red (mp-btn-danger-solid) and never colourless; the dismiss button is a
// plain secondary with no danger tint. Reference: CollectionTrashDialog.tsx.
// Dialogs portal to body, so query the document, not the render container.

const SOLID = "mp-btn-danger-solid";
const TINT = "mp-btn--danger-tint";

function footerButtons(): HTMLButtonElement[] {
  const footer = document.querySelector(".mp-dialog-footer") ?? document.body;
  return Array.from(footer.querySelectorAll("button"));
}

function assertDangerTintSecondary(btn: HTMLButtonElement | undefined, name: string) {
  expect(btn, `${name} confirm exists`).toBeTruthy();
  expect(btn!.className).toContain(TINT);
  expect(btn!.className).toContain("mp-btn--secondary");
  expect(btn!.className).not.toContain(SOLID);
}

function assertPlainDismiss(btn: HTMLButtonElement | undefined, name: string) {
  expect(btn, `${name} dismiss exists`).toBeTruthy();
  expect(btn!.className).not.toContain(TINT);
  expect(btn!.className).not.toContain(SOLID);
}

afterEach(cleanup);

describe("CONS-R13 destructive confirm button style", () => {
  it("CONS-R13 BatchConfirmDialog trash confirm is danger-tint secondary", () => {
    render(
      <BatchConfirmDialog
        open
        danger
        title="移到回收站"
        cancelLabel="取消"
        confirmLabel="移到回收站"
        removeLabel="移除"
        countText={(n) => `${n} 项`}
        sizeUnknownText={(n) => `${n} 项未知`}
        items={[{ id: "a", name: "a.bin", sizeBytes: 10 }]}
        onClose={vi.fn()}
        onConfirm={vi.fn()}
      />,
    );
    const [dismiss, confirm] = footerButtons();
    assertPlainDismiss(dismiss, "BatchConfirmDialog");
    assertDangerTintSecondary(confirm, "BatchConfirmDialog");
  });

  it("CONS-R13 TrashConfirmDialog permanent-empty confirm is danger-tint secondary", () => {
    const confirm: ConfirmState = { mode: "empty_all", count: 7, name: null, confirmationToken: "t", selection: "empty_all", origin: null };
    render(<TrashConfirmDialog confirm={confirm} onSubmit={vi.fn()} onClose={vi.fn()} />);
    const [dismiss, btn] = footerButtons();
    assertPlainDismiss(dismiss, "TrashConfirmDialog");
    assertDangerTintSecondary(btn, "TrashConfirmDialog");
  });

  it("CONS-R13 TransferDeleteDialog confirm is danger-tint secondary", () => {
    const tasks: TransferTask[] = [{ ...transferTask("completed"), queueKind: "download" }];
    render(<TransferDeleteDialog tasks={tasks} onExecute={vi.fn()} onClose={vi.fn()} />);
    const [dismiss, btn] = footerButtons();
    assertPlainDismiss(dismiss, "TransferDeleteDialog");
    assertDangerTintSecondary(btn, "TransferDeleteDialog");
  });

  it("CONS-R13 HistoryClearDialog confirm is danger-tint secondary", () => {
    const confirm: ClearConfirmState = { scope: { kind: "all" }, token: "t", affectedCount: 3, loadingToken: false, submitting: false, notice: null, origin: null };
    render(<HistoryClearDialog confirm={confirm} onCancel={vi.fn()} onConfirm={vi.fn()} />);
    const [dismiss, btn] = footerButtons();
    assertPlainDismiss(dismiss, "HistoryClearDialog");
    assertDangerTintSecondary(btn, "HistoryClearDialog");
  });

  it("CONS-R13 HistoryDeleteDialog confirm is danger-tint secondary", () => {
    const confirm: DeleteConfirmState = { entryIds: ["e1"], submitting: false, origin: null };
    render(<HistoryDeleteDialog confirm={confirm} onCancel={vi.fn()} onConfirm={vi.fn()} />);
    const [dismiss, btn] = footerButtons();
    assertPlainDismiss(dismiss, "HistoryDeleteDialog");
    assertDangerTintSecondary(btn, "HistoryDeleteDialog");
  });

  it("CONS-R13 BubbleConfirm file-deleting confirm is danger-tint secondary", () => {
    const rows = [{ taskId: "d0", name: "a.bin", state: "completed", source: "download" as const }];
    render(<BubbleConfirm mode="delete" tab="download" rows={rows} busy={false} onCancel={vi.fn()} onConfirm={vi.fn()} />);
    const dialog = document.querySelector(".mp-confirm-dialog")!;
    const boxes = Array.from(dialog.querySelectorAll<HTMLInputElement>("input[type=checkbox]"));
    expect(boxes.length).toBeGreaterThan(0);
    fireEvent.click(boxes[0]!);
    const [dismiss, btn] = Array.from(dialog.querySelectorAll(".mp-dialog-footer button"));
    assertDangerTintSecondary(btn as HTMLButtonElement, "BubbleConfirm");
    expect(dismiss!.className).not.toContain(SOLID);
  });

  it("CONS-R13 SearchOverlay clear-history confirm is danger-tint secondary", () => {
    const anchor = document.createElement("button");
    document.body.appendChild(anchor);
    render(
      <SearchOverlay
        anchor={anchor}
        history={["kw"]}
        supportedFilters={[]}
        activeFilter={null}
        onFilterChange={vi.fn()}
        onSubmit={vi.fn()}
        onRemoveHistory={vi.fn()}
        onClearHistory={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    fireEvent.click(document.querySelector(".mp-search-link-action")!);
    const confirm = Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.className.includes(TINT));
    assertDangerTintSecondary(confirm, "SearchOverlay");
  });

  it("CONS-R13 CloudTasksPage remove confirm is danger-tint secondary", async () => {
    const cloudTask: CloudTask = {
      taskId: "cloud-done", kind: "url", state: "completed", fileName: "已完成.mp4",
      sizeBytes: 1024, progressPermille: 1000, errorCode: null,
    };
    const page: CloudPage = { tasks: [cloudTask], nextCursor: null, pending: [] };
    const cloudPort: CloudPort = {
      pickTorrent: vi.fn(),
      precheck: vi.fn(),
      createTasks: vi.fn(),
      reconcileSubmission: vi.fn(),
      listTasks: vi.fn().mockResolvedValue(page),
      subscribe: vi.fn(() => vi.fn()),
      setPolling: vi.fn().mockResolvedValue({ enabled: true }),
      removeTask: vi.fn().mockResolvedValue(true),
      readClipboardMagnet: vi.fn(),
    };
    render(
      <CloudTasksPage
        sessionId="session-1"
        port={cloudPort}
        snapshot={{
          sessionId: "session-1", revision: 1, polling: true, unavailable: false,
          active: [], unresolved: [], completedCount: 1, failedCount: 0,
          transferredBytes: 0, totalBytes: 0,
        }}
        snapshotError={null}
        canCreate
        canRemove
        canReconcile
        initialFilter="completed"
        refreshToken={0}
        onNewTask={vi.fn()}
        onSessionChanged={vi.fn()}
        prefetchedPage={page}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "更多操作 已完成.mp4" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "移除记录" }));
    const dialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
    expect(dialog.querySelector(".mp-detail-close")).toBeNull();
    const [dismiss, btn] = Array.from(dialog.querySelectorAll<HTMLButtonElement>(".mp-dialog-footer button"));
    assertPlainDismiss(dismiss, "CloudTasksPage");
    assertDangerTintSecondary(btn, "CloudTasksPage");
    expect(cloudPort.removeTask).not.toHaveBeenCalled();
    if (!btn) throw new Error("CloudTasksPage confirm button missing");
    fireEvent.click(btn);
    await waitFor(() => expect(cloudPort.removeTask).toHaveBeenCalledWith({ expectedSessionId: "session-1", taskId: "cloud-done" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "移除云任务记录？" })).toBeNull());
  });
});
