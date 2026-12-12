// @vitest-environment jsdom
// SEL-R1/R2/R3 (manage lane): Playback history, My Shares, the transfer queues and the
// archive entries carry badge row controls and a header 全选 / 取消全选 group toggle that
// changes the real selection; the toggle replaces the selection outright and resets the
// range anchor.
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HistoryPage, type HistoryEntry, type HistoryPort } from "../../src/features/history";
import { SharesPage } from "../../src/features/shares";
import { TransfersPage } from "../../src/features/transfers";
import { ArchivePreviewPage } from "../../src/features/archive";
import { createInitialTransfersState, replaceTransferSelection } from "../../src/features/transfers/state/reducer";
import type { ArchiveEntry, ArchivePort } from "../../src/features/archive";
import type { ShareRecord } from "../../src/features/shares/state/types";
import { record, sharePort } from "./share-fixture";
import { port as transferPort, snapshot as transferSnapshot, task as transferTask } from "./transfer-fixture";

afterEach(cleanup);

const fixedNow = () => new Date("2026-11-22T12:00:00Z");

const selectedCaption = (count: number) =>
  document.querySelector(`.mp-selection-header [aria-label="已选 ${count} 项"]`);

const selectAllButton = () => screen.getByRole("button", { name: "全选" });
const deselectAllButton = () => screen.getByRole("button", { name: "取消全选" });

describe("SEL-manage history", () => {
  function historyRows(count: number): HistoryEntry[] {
    return Array.from({ length: count }, (_, index) => ({
      entryId: `h-${index + 1}`,
      eventId: `h-${index + 1}-ev`,
      name: `视频 ${index + 1}.mp4`,
      category: "video" as const,
      status: "resumable" as const,
      updatedAt: "2026-11-22T10:00:00Z",
      positionMs: 30_000,
      durationMs: 100_000,
    }));
  }

  async function mountHistory(count = 3) {
    const port: HistoryPort = {
      list: vi.fn(async () => ({ entries: historyRows(count) })),
      issueClearToken: vi.fn(async () => ({ token: "tok-1", affectedCount: count })),
      clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
      deleteEntries: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    };
    render(<HistoryPage sessionId="s" historyPort={port} now={fixedNow} />);
    await waitFor(() => expect(document.querySelectorAll(".mp-history-row").length).toBe(count));
  }

  it("sel_manage_history_badge_and_group_toggle_actually_toggle", async () => {
    await mountHistory();
    // SEL-R1: the badge sits inside the (clipping) thumb, one checkbox per loaded row.
    expect(document.querySelectorAll(".mp-history-thumb [role=checkbox]")).toHaveLength(3);

    fireEvent.click(selectAllButton());
    expect(selectedCaption(3)).not.toBeNull();
    fireEvent.click(deselectAllButton());
    expect(selectedCaption(3)).toBeNull();
    for (const row of document.querySelectorAll(".mp-history-thumb [role=checkbox]")) {
      expect(row).toHaveAttribute("aria-checked", "false");
    }

    // Actual row toggle: the badge click deselects only its own row (additive).
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 视频 2.mp4" }));
    expect(selectedCaption(1)).not.toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 视频 2.mp4" }));
    expect(selectedCaption(1)).toBeNull();
  });

  it("sel_manage_history_toggle_replaces_selection_and_resets_anchor", async () => {
    await mountHistory();
    const first = document.querySelectorAll<HTMLElement>(".mp-history-row")[0]!;
    const third = document.querySelectorAll<HTMLElement>(".mp-history-row")[2]!;

    // Range from the click anchor selects rows one..three.
    fireEvent.click(first);
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 视频 3.mp4" }), { shiftKey: true });
    expect(selectedCaption(3)).not.toBeNull();

    fireEvent.click(deselectAllButton());
    fireEvent.click(selectAllButton());
    expect(selectedCaption(3)).not.toBeNull();

    // SEL-R3: after the group toggle the anchor is reset, so a Shift badge click is a
    // plain additive toggle (removes one) instead of re-extending the old range.
    fireEvent.click(withinRow(third, "选择 视频 3.mp4"), { shiftKey: true });
    expect(selectedCaption(2)).not.toBeNull();
  });
});

function withinRow(row: HTMLElement, name: string): HTMLElement {
  const control = Array.from(row.querySelectorAll<HTMLElement>("[role=checkbox]"))
    .find((node) => node.getAttribute("aria-label") === name);
  if (!control) throw new Error(`checkbox missing in row: ${name}`);
  return control;
}

describe("SEL-manage shares", () => {
  const second: ShareRecord = { ...record, id: "share-b", name: "行程计划.pdf", entryKind: "file" };

  async function mountShares() {
    render(<SharesPage sessionId="s"
      port={sharePort({ list: vi.fn(async () => ({ items: [record, second], counts: null, nextCursor: null })) })}
      contentRevision={0} onSessionChanged={vi.fn()} />);
    await screen.findByText(record.name);
  }

  it("sel_manage_shares_button_replaces_header_checkbox_and_toggles_both_directions", async () => {
    await mountShares();
    // SEL-R2: no checkbox survives in the table header; the toggle is a header button.
    expect(document.querySelectorAll("thead [role=checkbox]")).toHaveLength(0);
    expect(selectAllButton()).toBeEnabled();

    // Actual toggle: selecting both rows through the button, then clearing them.
    fireEvent.click(selectAllButton());
    expect(selectedCaption(2)).not.toBeNull();
    expect(screen.getByRole("checkbox", { name: `选择 ${record.name}` })).toHaveAttribute("aria-checked", "true");
    fireEvent.click(deselectAllButton());
    expect(selectedCaption(2)).toBeNull();
    expect(screen.getByRole("checkbox", { name: `选择 ${record.name}` })).toHaveAttribute("aria-checked", "false");

    // Partial selection then 全选 replaces with every loaded id (no union semantics needed
    // but the state must end exactly at all visible ids).
    fireEvent.click(screen.getByRole("checkbox", { name: `选择 ${second.name}` }));
    fireEvent.click(selectAllButton());
    expect(selectedCaption(2)).not.toBeNull();
  });

  it("sel_manage_shares_badge_tiles_are_siblings_of_the_name_button", async () => {
    await mountShares();
    const cells = document.querySelectorAll(".mp-share-row-name-cell");
    expect(cells).toHaveLength(2);
    for (const cell of cells) {
      // SEL-PR-1: aria-hidden visual tile wrapped, badge overlaid, name button a sibling.
      const tile = cell.querySelector(".mp-selection-tile");
      const nameButton = cell.querySelector(".mp-share-row-name");
      expect(tile?.querySelector(".mp-type-tile")).not.toBeNull();
      expect(tile?.querySelector("[role=checkbox]")).not.toBeNull();
      expect(nameButton?.querySelector(".mp-type-tile")).toBeNull();
      expect(tile?.parentElement).toBe(nameButton?.parentElement);
    }
    // No nested buttons anywhere in the name cell.
    for (const cell of cells) expect(cell.querySelectorAll("button button")).toHaveLength(0);
  });
});

describe("SEL-manage transfers", () => {
  const sourceWith = (...tasks: ReturnType<typeof transferTask>[]) => {
    const source = transferPort();
    vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...transferSnapshot(0, ...tasks) });
      return vi.fn();
    });
    return source;
  };

  it("sel_manage_transfer_toggle_is_an_exact_replacement", () => {
    const base = {
      ...createInitialTransfersState("session-1"),
      tasks: [transferTask(), { ...transferTask(), transferId: "task-2", name: "second.bin" }],
      selectedIds: ["ghost-task"],
    };
    // SEL-R3: the replacement drops ids outside the freshly passed visible scope.
    expect(replaceTransferSelection(base, ["task-2", "task-1"]).selectedIds).toEqual(["task-2", "task-1"]);
    expect(replaceTransferSelection(base, []).selectedIds).toEqual([]);
  });

  it("sel_manage_transfer_header_button_toggles_real_rows", async () => {
    render(<TransfersPage sessionId="session-1" transferPort={sourceWith(
      transferTask(), { ...transferTask(), transferId: "task-2", name: "second.bin" },
    )} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
    await screen.findByText("fixture.bin");

    fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
    expect(selectedCaption(1)).not.toBeNull();

    fireEvent.click(selectAllButton());
    expect(selectedCaption(2)).not.toBeNull();
    fireEvent.click(deselectAllButton());
    expect(selectedCaption(2)).toBeNull();
  });
});

describe("SEL-manage archive", () => {
  const entry = (path: string, isDirectory = false): ArchiveEntry => ({
    path, isDirectory, sizeBytes: 128, modifiedAt: null,
  });

  async function mountArchive() {
    const port: ArchivePort = {
      listEntries: vi.fn(async () => ({
        archiveName: "归档包.zip", encrypted: false, passwordRequired: false,
        usesDefaultDestination: false, nextCursor: null,
        entries: [entry("docs", true), entry("readme.txt")],
      })),
      issueOperationId: vi.fn(async () => "op-1"),
      startExtract: vi.fn(async () => ({ operationId: "op-1", extractId: "job-1", state: "extracting" as const })),
      getStatus: vi.fn(async () => ({ state: "completed" as const, completedCount: 0, totalCount: 0, extractId: "job-1" })),
    };
    render(<ArchivePreviewPage sessionId="session-1" archiveFileId="a-1" archiveName="归档包.zip"
      port={port} canExtract onBack={vi.fn()} onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} />);
    await screen.findByText("已加载 2 项");
  }

  it("sel_manage_archive_badge_preserves_labels_and_toggle_all", async () => {
    await mountArchive();
    // No reserved checkbox column; the badge rides the icon tile (role=checkbox kept).
    expect(document.querySelectorAll(".mp-archive-entry .mp-checkbox")).toHaveLength(0);
    expect(document.querySelectorAll(".mp-archive-entry [role=checkbox]")).toHaveLength(2);
    // Auto-default: the freshly loaded paths start selected, via path as entry id.
    expect(screen.getByText("已选 2 项")).toBeVisible();

    // SEL-R4: an actual badge toggle changes the selection (no range semantics).
    fireEvent.click(screen.getByRole("checkbox", { name: "取消选择 readme.txt" }), { ctrlKey: true });
    expect(screen.getByText("已选 1 项")).toBeVisible();
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 readme.txt" }));
    expect(screen.getByText("已选 2 项")).toBeVisible();

    // The location-row 取消全选 / 全选 toggle keeps working over the extraction scope.
    fireEvent.click(deselectAllButton());
    expect(screen.getByText("已选 0 项")).toBeVisible();
    fireEvent.click(selectAllButton());
    expect(screen.getByText("已选 2 项")).toBeVisible();
  });
});
