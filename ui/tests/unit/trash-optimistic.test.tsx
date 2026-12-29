import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { expectStepsAside } from "./helpers/stepsAside";
import { TrashPage } from "../../src/features/trash/TrashPage";
import type { TrashDeleteResult, TrashPort } from "../../src/features/trash/state/types";
import {
  applyTrashDeleteResult,
  beginTrashLoadMore,
  createInitialTrashState,
  removeTrashEntries,
  restoreTrashEntries,
} from "../../src/features/trash/state/reducer";
import type { TrashEntry } from "../../src/features/trash";

const item = (id: string, name: string): TrashEntry => ({ id, name, kind: "file", category: "doc", sizeBytes: 1, purgeAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null });

it("BRW-B13 trash restore/delete depart immediately and failed rows return in original non-name order", () => {
  const z = item("z", "Z"); const a = item("a", "A"); const m = item("m", "M");
  const state = { ...createInitialTrashState("s"), items: [z, a, m], selectedIds: [z.id, m.id] };
  const departed = removeTrashEntries(state, [z.id, m.id]);
  expect(departed.items).toEqual([a]);
  expect(restoreTrashEntries(departed, [{ ...z, optimisticIndex: 0 }, { ...m, optimisticIndex: 2 }]).items.map((x) => x.id)).toEqual(["z", "a", "m"]);
});

it("TRH-FIX-1 last delete flips to empty", () => {
  const last = item("last", "Last");
  const state = {
    ...createInitialTrashState("s"),
    items: [last],
    selectedIds: [last.id],
    selectionAnchorId: last.id,
    loadStatus: "ready" as const,
    paginationStatus: "exhausted" as const,
  };

  const next = applyTrashDeleteResult(
    state,
    [{ entryId: last.id, name: last.name, outcome: "succeeded" }],
    2,
    0,
  );

  expect(next.items).toEqual([]);
  expect(next.selectedIds).toEqual([]);
  expect(next.selectionAnchorId).toBeNull();
  expect(next.loadStatus).toBe("empty");
  expect(next.paginationStatus).toBe("exhausted");
  expect(next.discoveredTotalCount).toBe(0);
});

it("TRH-FIX-1 last restore flips to empty", () => {
  const last = item("last", "Last");
  const state = {
    ...createInitialTrashState("s"),
    items: [last],
    selectedIds: [last.id],
    selectionAnchorId: last.id,
    loadStatus: "ready" as const,
    paginationStatus: "exhausted" as const,
  };

  const next = removeTrashEntries(state, [last.id]);

  expect(next.items).toEqual([]);
  expect(next.selectedIds).toEqual([]);
  expect(next.selectionAnchorId).toBeNull();
  expect(next.loadStatus).toBe("empty");
  expect(next.paginationStatus).toBe("exhausted");
});

it("TRH-FIX-1 rollback restores ready", () => {
  const last = item("last", "Last");
  const state = {
    ...createInitialTrashState("s"),
    items: [last],
    loadStatus: "ready" as const,
    paginationStatus: "exhausted" as const,
  };
  const departed = removeTrashEntries(state, [last.id]);

  const rolledBack = restoreTrashEntries(departed, [last]);

  expect(rolledBack.items).toEqual([last]);
  expect(rolledBack.loadStatus).toBe("ready");
});

it("TRH-FIX-1 more pages load next page instead of showing empty", () => {
  const last = item("last", "Last");
  const state = {
    ...createInitialTrashState("s"),
    items: [last],
    loadStatus: "ready" as const,
    paginationStatus: "has_more" as const,
    nextCursor: "page-2",
  };

  const departed = removeTrashEntries(state, [last.id]);
  const loading = beginTrashLoadMore(departed);

  expect(departed.loadStatus).not.toBe("empty");
  expect(departed.paginationStatus).toBe("has_more");
  expect(loading.paginationStatus).toBe("loading_more");
  expect(loading.inFlight).toMatchObject({ cursor: "page-2", kind: "append" });
});

it("lc126_trash_confirm_steps_aside", async () => {
  if (!HTMLDialogElement.prototype.showModal) {
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  }
  if (!HTMLDialogElement.prototype.close) {
    HTMLDialogElement.prototype.close = function () { this.open = false; };
  }
  let rejectDelete!: (error: unknown) => void;
  const trashEntry = item("entry-1", "demo.bin");
  const trashPort: TrashPort = {
    list: vi.fn(async () => ({ items: [trashEntry], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1 })),
    restore: vi.fn(async () => ({ status: "restored" as const, results: [], targetLabel: "根目录" })),
    issueConfirmation: vi.fn(async () => ({
      confirmationToken: "tok-1",
      scope: { kind: "delete_selected" as const, targetIds: ["entry-1"] },
    })),
    deletePermanently: vi.fn(() => new Promise<TrashDeleteResult>((_, reject) => { rejectDelete = reject; })),
    reconcileMutation: vi.fn(async () => ({ status: "unresolved" as const, results: [] })),
  };
  render(
    <TrashPage
      sessionId="s1"
      trashPort={trashPort}
      onSessionChanged={vi.fn()}
    />,
  );
  const row = await screen.findByText("demo.bin");
  fireEvent.click(row.closest("[role='option'], tr, .mp-file-row") ?? row);
  fireEvent.click(screen.getByRole("button", { name: "更多操作 demo.bin" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "删除" }));
  const confirmBtn = await waitFor(() => {
    const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
    expect(btn).not.toBeNull();
    return btn!;
  });
  await expectStepsAside({
    confirm: () => {
      fireEvent.click(confirmBtn);
    },
    fail: async () => {
      await act(async () => {
        rejectDelete(new Error("boom"));
      });
    },
    expectAfterFailure: () => {
      expect(screen.getByText("demo.bin")).toBeVisible();
    },
  });
});
