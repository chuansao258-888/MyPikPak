import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it } from "vitest";
import { expectStepsAside } from "./helpers/stepsAside";
import { TrashConfirmDialog } from "../../src/features/trash/dialogs/TrashConfirmDialog";
import type { ConfirmState } from "../../src/features/trash/state/types";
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
  let rejectDelete!: (error: unknown) => void;
  const portDelete = () => new Promise<void>((_, reject) => { rejectDelete = reject; });
  function Harness() {
    const [confirm, setConfirm] = useState<ConfirmState | null>({
      mode: "delete_selected",
      count: 1,
      name: "demo.bin",
      selection: "entry-1",
      confirmationToken: "tok-1",
      origin: null,
    });
    const [error, setError] = useState<string | null>(null);
    return (
      <div>
        {confirm ? (
          <TrashConfirmDialog
            confirm={confirm}
            onClose={() => setConfirm(null)}
            onSubmit={() => {
              setConfirm(null);
              void portDelete().catch(() => setError("删除失败"));
            }}
          />
        ) : null}
        {error ? <p role="status">{error}</p> : null}
      </div>
    );
  }
  render(<Harness />);
  await expectStepsAside({
    confirm: () => {
      fireEvent.click(screen.getByRole("button", { name: "永久删除" }));
    },
    fail: () => {
      rejectDelete(new Error("boom"));
    },
    expectAfterFailure: () => {
      expect(screen.getByText("删除失败")).toBeVisible();
    },
  });
});
