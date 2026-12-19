import fs from "node:fs";
import path from "node:path";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { TrashPage, type TrashPort } from "../../src/features/trash";
import { SelectionCircle } from "../../src/components/SelectionCircle";
import { clearFacetSnapshots, peekFacetSnapshot } from "../../src/features/files/state/facetSnapshots";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const readSrc = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");

const selectedCaption = (count: number) =>
  document.querySelector(`.mp-selection-header [aria-label="已选 ${count} 项"]`);

const entry = (id: string): DriveEntry => ({
  id, name: id, kind: "file", category: "video", sizeBytes: 1, modifiedAt: "2026-11-20T10:00:00Z", starred: false,
});

function filesShell(sessionId: string, drivePort: DrivePort, facet: "recent" | "starred" | null) {
  return (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <FilesPage sessionId={sessionId} drivePort={drivePort} rootResetSignal={0} facet={facet} onSessionChanged={vi.fn()} />
    </div>
  );
}

describe("BRW-B21 switching pages never shows an empty frame", () => {
  it("brw_b21a_facet_switch_never_renders_empty_body", async () => {
    clearFacetSnapshots();
    const rows: Record<string, DriveEntry[]> = {
      files: [entry("f1.mp4"), entry("f2.mp4")],
      recent: [entry("r1.mp4"), entry("r2.mp4")],
      starred: [entry("s1.jpg")],
    };
    const listFacet = vi.fn(async (input: { facet: string }) => ({ items: [...(rows[input.facet] ?? [])], nextCursor: null }));
    const listDirectory = vi.fn(async () => ({ items: [...(rows.files ?? [])], nextCursor: null }));
    const drivePort: DrivePort = { listDirectory, listFacet };
    // The first row commits before useDirectoryListing saves its snapshot in a passive effect.
    // Flush the resolved mocks and effects on cold visits only. Re-entry below must stay synchronous.
    const view = await act(async () => render(filesShell("s1", drivePort, null)));
    await screen.findByText("f1.mp4");
    // BRW-B21a: the drive root keeps a session snapshot like the facets do.
    expect(peekFacetSnapshot("s1", null)).not.toBeNull();

    await act(async () => view.rerender(filesShell("s1", drivePort, "recent")));
    await screen.findByText("r1.mp4");
    await act(async () => view.rerender(filesShell("s1", drivePort, "starred")));
    await screen.findByText("s1.jpg");

    // Switching back between two non-empty scopes commits rows in the same render:
    // no intermediate state with an empty body (no loading placeholder, rows painted).
    view.rerender(filesShell("s1", drivePort, "recent"));
    expect(screen.getByText("r1.mp4")).toBeInTheDocument();
    expect(document.querySelector(".mp-files-loading-placeholder")).toBeNull();

    view.rerender(filesShell("s1", drivePort, null));
    expect(screen.getByText("f1.mp4")).toBeInTheDocument();
    expect(document.querySelector(".mp-files-loading-placeholder")).toBeNull();

    // The re-entry re-issues page 1 as a silent revalidation (snapshot + one request).
    expect(listFacet.mock.calls.filter((call) => call[0].facet === "recent").length).toBeGreaterThanOrEqual(2);
    expect(listDirectory.mock.calls.length).toBeGreaterThanOrEqual(2);
  });
});

describe("BRW-B22 selection circles", () => {
  const drivePortWith = (ids: string[]): DrivePort => ({
    listDirectory: async () => ({ items: ids.map((id) => entry(id)), nextCursor: null }),
  });

  it("brw_b22a_circle_click_toggles_additively", async () => {
    clearFacetSnapshots();
    render(filesShell("s1", drivePortWith(["a.mp4", "b.mp4", "c.mp4"]), null));
    await screen.findByText("b.mp4");
    const circle = (name: string) => screen.getByRole("checkbox", { name: `选择 ${name}` });

    // Row-body click keeps BRW-B14 semantics (plain click = single selection).
    fireEvent.click(screen.getByText("a.mp4"));
    expect(selectedCaption(1)).not.toBeNull();

    fireEvent.click(circle("c.mp4"));
    expect(selectedCaption(2)).not.toBeNull();

    // Re-clicking the circle removes that item (additive toggle).
    fireEvent.click(circle("a.mp4"));
    expect(selectedCaption(1)).not.toBeNull();
    expect(screen.getByRole("checkbox", { name: "选择 c.mp4" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("checkbox", { name: "选择 a.mp4" })).toHaveAttribute("aria-checked", "false");

    // Shift+click on a circle extends a range from the anchor (anchor a → target b), kept
    // additive over the existing selection.
    fireEvent.click(circle("b.mp4"), { shiftKey: true });
    expect(selectedCaption(3)).not.toBeNull();
    expect(screen.getByRole("checkbox", { name: "选择 b.mp4" })).toHaveAttribute("aria-checked", "true");
    // A plain circle click removes only its own item.
    fireEvent.click(circle("c.mp4"));
    expect(selectedCaption(2)).not.toBeNull();
    expect(screen.getByRole("checkbox", { name: "选择 c.mp4" })).toHaveAttribute("aria-checked", "false");
  });

  it("brw_b22a_circles_visible_on_all_rows_in_selection_mode", async () => {
    clearFacetSnapshots();
    render(filesShell("s2", drivePortWith(["a.mp4", "b.mp4"]), null));
    await screen.findByText("a.mp4");

    // Every grid card owns one circle control.
    expect(document.querySelectorAll(".mp-file-grid .mp-file-card [role=checkbox]")).toHaveLength(2);
    expect(document.querySelector(".mp-file-grid")?.classList.contains("mp-selecting")).toBe(false);

    fireEvent.click(screen.getByRole("checkbox", { name: "选择 a.mp4" }));
    // Selection mode: the container flags every row's circle visible (CSS contract below).
    expect(document.querySelector(".mp-file-grid")?.classList.contains("mp-selecting")).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
    await screen.findByText("a.mp4");
    expect(document.querySelectorAll(".mp-list-panel .mp-file-row [role=checkbox]")).toHaveLength(2);
    expect(document.querySelector(".mp-list-panel")?.classList.contains("mp-selecting")).toBe(true);

    const css = readSrc("src/components/styles/components/selection-circle.css");
    expect(css).toMatch(/\.mp-select-circle\s*\{[^}]*opacity:\s*0;/);
    // BRW-B22-R1: the unselected ring border is an ink token (>= 3:1 on rows and card tints).
    expect(css).toMatch(/\.mp-select-circle-ring\s*\{[^}]*border:\s*1\.5px solid var\(--color-ink-subtle\);/);
    expect(css).toMatch(/\.mp-selecting \.mp-file-row \.mp-select-circle/);
    expect(css).toMatch(/\.mp-selecting \.mp-file-card \.mp-select-circle/);
    // The old tile badge is gone from FileRow (one indicator, not two).
    expect(readSrc("src/components/FileRow.tsx")).not.toMatch(/mp-type-check-badge/);
  });
});

describe("BRW-B22a shared circle: mixed state and label override (group select-all)", () => {
  it("brw_b22c_indeterminate_reports_mixed_and_paints_dash", () => {
    render(<SelectionCircle entryId="*" name="全选" label="全选" selected={false} indeterminate onSelect={vi.fn()} />);
    const circle = screen.getByRole("checkbox", { name: "全选" });
    expect(circle).toHaveAttribute("aria-checked", "mixed");
    expect(circle.querySelector(".mp-select-circle-dash")).not.toBeNull();

    const css = readSrc("src/components/styles/components/selection-circle.css");
    expect(css).toMatch(/\.mp-select-circle\[aria-checked="mixed"\] \.mp-select-circle-ring/);
    expect(css).toMatch(/\.mp-select-circle-dash\s*\{[^}]*background:\s*currentColor;/);
  });

  it("brw_b22c_selected_and_plain_states_keep_check_and_default_label", () => {
    const onSelect = vi.fn();
    render(<SelectionCircle entryId="a" name="a.mp4" label="选择 a.mp4" selected onSelect={onSelect} />);
    const circle = screen.getByRole("checkbox", { name: "选择 a.mp4" });
    expect(circle).toHaveAttribute("aria-checked", "true");
    expect(circle.querySelector("svg[data-icon=\"check\"]")).not.toBeNull();
    fireEvent.click(circle);
    expect(onSelect).toHaveBeenCalledWith("a", { additive: true, range: false });

    render(<SelectionCircle entryId="b" name="b.mp4" label="选择 b.mp4" selected={false} indeterminate={false} onSelect={vi.fn()} />);
    const unchecked = screen.getByRole("checkbox", { name: "选择 b.mp4" });
    expect(unchecked).toHaveAttribute("aria-checked", "false");
    expect(unchecked.querySelector(".mp-select-circle-dash")).toBeNull();
  });
});

describe("BRW-B22 selection header", () => {
  const trashPort: TrashPort = {
    list: async () => ({
      items: [
        { id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const, sizeBytes: 10, deletedAt: null,
          originalParentId: null, originalPathLabel: "根目录", retentionLabel: null },
        { id: "t2", name: "废稿.docx", kind: "file" as const, category: "doc" as const, sizeBytes: 20, deletedAt: null,
          originalParentId: null, originalPathLabel: "根目录", retentionLabel: null },
      ],
      nextCursor: null, discoveredTotalCount: 2, scopeEpoch: 0,
    }),
    restore: vi.fn(),
    issueConfirmation: vi.fn(),
    deletePermanently: vi.fn(),
    empty: vi.fn(),
  };

  it("brw_b22b_selection_summary_height_matches_header_controls", async () => {
    render(<TrashPage sessionId="s" trashPort={trashPort} listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
    await screen.findByText("旧项目.zip");
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 旧项目.zip" }));

    const summary = document.querySelector<HTMLElement>(".mp-selection-header")!;
    expect(summary).toBeTruthy();
    expect(within(summary).getByLabelText("已选 1 项")).toBeTruthy();
    // The capsule sits inside the header title row (no fixed overlay above the list).
    expect(summary.closest(".mp-content-title-row")).not.toBeNull();
    // Page tools stay available in selection mode; the view toggle keeps its place.
    // TOP-R2b: 清空回收站 stays while selected; the selection actions are appended after it.
    expect(within(summary).getByRole("button", { name: "取消选择" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "刷新" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "清空回收站" })).toBeTruthy();
    expect(document.querySelector(".mp-content-title-row")!.textContent).toContain("永久删除");
    expect(screen.getByRole("button", { name: "网格视图" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "列表视图" })).toBeTruthy();

    const css = readSrc("src/components/styles/components/content.css");
    const body = css.match(/\.mp-selection-header\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(body).toContain("height: var(--pinned-title-row-height, 36px)");
    expect(body).not.toContain("position: fixed");
    // The 36 px token is the header row height the controls share.
    expect(readSrc("src/components/styles/tokens.css")).toContain("--pinned-title-row-height: 36px");
  });
});
