import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { transferRowActions, TransferRowButtons, type TransferRowHandlers } from "../../src/features/transfers/components/transferRowActions";
import { canResumeTransfer, transferRowActionIds, type TransferRowScope } from "../../src/features/transfers/state/rowActions";
import type { TransferTask } from "../../src/features/transfers";
import { task } from "./transfer-fixture";

// Review B4 and gate UI-G6: one function decides what a transfer row can do.
const download: TransferRowScope = { upload: false, canRun: true, canReconcile: false, canReselect: false };
const upload: TransferRowScope = { upload: true, canRun: true, canReconcile: true, canReselect: true };
const failed = (code: string, retry: "manual" | "never") => ({ code, messageKey: "transfer.source_failed", retry }) as TransferTask["error"];

describe("B4 transferRowActionIds", () => {
  it.each<[string, TransferTask, TransferRowScope, string[]]>([
    ["running download", task("running"), download, ["pause", "delete"]],
    ["paused download", task("paused"), download, ["resume", "delete"]],
    ["failed download", task("failed"), download, ["retry", "delete"]],
    ["completed download", task("completed"), download, ["reveal", "delete"]],
    ["paused download without a runner", task("paused"), { ...download, canRun: false }, ["delete"]],
    ["being prepared", { ...task("running"), pendingKind: "preparing" }, download, ["delete"]],
    ["not accepted yet", { ...task("failed"), pendingKind: "notAdded", pendingRequestId: "r" }, download, ["retry-pending", "delete"]],
    ["completed upload", task("completed"), upload, ["delete"]],
    ["failed upload to try again", { ...task("failed"), error: failed("transport", "manual") }, upload, ["retry", "delete"]],
    ["failed upload that cannot be tried again", { ...task("failed"), error: failed("transport", "never") }, upload, ["delete"]],
    ["upload with an unknown outcome", { ...task("failed"), error: failed("outcome_unknown", "never") }, upload, ["reconcile", "delete"]],
    ["upload of a changed file", { ...task("failed"), error: failed("source_changed", "never") }, upload, ["reselect", "delete"]],
    ["paused upload of an unreadable file", { ...task("paused"), error: failed("source_unreadable", "never") }, upload, ["reselect", "delete"]],
  ])("%s", (_name, row, scope, expected) => {
    expect(transferRowActionIds(row, scope)).toEqual(expected);
  });

  it("全部继续 follows the same rule as the row", () => {
    const unreadable = { ...task("paused"), error: failed("source_unreadable", "never") };
    expect(canResumeTransfer(unreadable, true)).toBe(false);
    expect(canResumeTransfer(unreadable, false)).toBe(true);
    expect(canResumeTransfer(task("running"), false)).toBe(false);
  });
});

it("B4 the buttons of a row are the first group of its menu, 删除 stays in the menu", () => {
  const handlers = { onRetryPending: vi.fn(), onControl: vi.fn(), onReconcile: vi.fn(), onReselect: vi.fn(), onReveal: vi.fn(), onDelete: vi.fn() } satisfies TransferRowHandlers;
  const row = task("pausing");
  const [actions, removal] = transferRowActions(row, { upload: false, canRun: true }, handlers);
  expect(actions!.map((action) => [action.id, action.disabled])).toEqual([["pause", true]]);
  expect(removal!.map((action) => action.id)).toEqual(["delete"]);
  render(<TransferRowButtons task={row} actions={actions!} onMore={vi.fn()} />);
  expect(screen.getByRole("button", { name: "暂停 fixture.bin" })).toBeDisabled();
  expect(screen.getByRole("button", { name: /^更多操作/ })).toBeEnabled();
  expect(screen.queryByRole("button", { name: /移除|删除/ })).toBeNull();
});
