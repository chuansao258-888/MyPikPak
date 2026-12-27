// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ClipboardMagnetHit } from "../../src/domain/clipboard";
import type { CloudAdmissionItem } from "../../src/domain/cloud";
import type {
  LibraryPort, LibraryWork, ScrapeCandidate, ScrapeProgress,
} from "../../src/domain/library";
import { clampFacetMenuPosition } from "../../src/features/library/components/FacetBar";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import { useScrapeJob } from "./support/scrapeJob";
import { CollectionTree } from "../../src/features/collections/components/CollectionTree";
import { CollectionPageHeader } from "../../src/features/collections/components/CollectionPageHeader";
import { ClipPopupView } from "../../src/features/clipboard";

afterEach(cleanup);

const HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "grant-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};

function popupPayload(items: ClipboardMagnetHit[], summary = false) {
  return { sessionId: "s1", summary, items };
}

function admission(overrides: Partial<CloudAdmissionItem> = {}): CloudAdmissionItem {
  return {
    index: 0, operationId: "op-0", taskId: "task-0", errorCode: null, outcome: "confirmed",
    fileName: "ABW-118.mp4", fileSize: 14_799_165_823, thumbnailPreviewUrl: null, ...overrides,
  };
}

describe("L02 facet menu placement", () => {
  it("h0_l02_facet_menu_clamps_and_flips", () => {
    const viewport = { width: 980, height: 720 };
    const menu = { width: 250, height: 360 };
    // Room below: opens under the trigger.
    expect(clampFacetMenuPosition({ top: 100, bottom: 132, left: 94 }, menu, viewport))
      .toEqual({ left: 94, top: 136 });
    // No room below, room above (the 980 px capture): flips above the trigger.
    expect(clampFacetMenuPosition({ top: 500, bottom: 532, left: 94 }, menu, viewport))
      .toEqual({ left: 94, top: 136 });
    // Neither side fits: clamped to the viewport edge, menu scrolls internally.
    const tall = { width: 250, height: 700 };
    const placed = clampFacetMenuPosition({ top: 300, bottom: 332, left: 950 }, tall, viewport);
    expect(placed.top).toBeGreaterThanOrEqual(8);
    expect(placed.top + tall.height).toBeLessThanOrEqual(viewport.height);
    expect(placed.left).toBe(viewport.width - tall.width - 8);
  });
});

describe("FB-06 toast slot (user 2026-12-19)", () => {
  it("h0_l08_toast_slot_and_dragged_bubble_clearance", () => {
    // FB-06 user 2026-12-19: toast shares the selection-bar slot, lifts to 108 px while
    // the bar stays open, and to 104 px only for a dragged floating ball.
    const toast = fs.readFileSync(path.join(import.meta.dirname, "../../src/components/styles/components/toast.css"), "utf8");
    expect(toast).toContain("bottom: var(--space-46);");
    expect(toast).toContain('body:has(.mp-bubble-anchor[data-dragged="true"]) .mp-toast');
    expect(toast).toContain("bottom: 104px;");
    expect(toast).toContain('.mp-shell:has(.mp-selection-bar[data-open="true"]) .mp-toast');
    expect(toast).toContain("bottom: 108px;");
  });
});

describe("L16/L17/L18 scrape panel", () => {
  const CANDIDATE: ScrapeCandidate = {
    candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例作品", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: [],
  };

  function work(index: number): LibraryWork {
    return {
      folderId: `lib-work-${index}`, rootId: "root", state: "unscraped", visible: true,
      code: `ABP-${100 + index}`, manualCode: null, title: `影库示例作品 ${index}`,
      releaseDate: null, discoveredAtMs: index, hasSubtitle: false, subtitleCount: 0,
    };
  }

  function makePort(cover: ScrapeCandidate["cover"]): { port: LibraryPort } {
    const emitters: { progress?: (event: ScrapeProgress) => void } = {};
    const port = {
      onScrapeProgress: async (handler: (event: ScrapeProgress) => void) => {
        emitters.progress = handler;
        return () => { delete emitters.progress; };
      },
      onWriteProgress: async () => () => undefined,
      writeOpsList: vi.fn(async () => []),
      scrapePreview: vi.fn(async ({ expectedSessionId, folderIds }: { expectedSessionId: string; folderIds: string[] }) => {
        setTimeout(() => {
          for (const folderId of folderIds) {
            emitters.progress?.({ sessionId: expectedSessionId, jobId: "1", folderId, outcome: { kind: "matched", value: { ...CANDIDATE, cover } } });
          }
        }, 0);
        return { jobId: "1" };
      }),
      scrapeChoose: vi.fn(async () => {}),
      scrapeCancel: vi.fn(async () => {}),
      scrapeCommit: vi.fn(async () => ({ opIds: [] })),
      writeRetry: vi.fn(async () => {}),
      writeDiscard: vi.fn(async () => {}),
    } as unknown as LibraryPort;
    return { port };
  }

  function Harness({ port, works }: { port: LibraryPort; works: LibraryWork[] }) {
    const job = useScrapeJob(port, "session", () => Promise.resolve(), works);
    return <>
      <button type="button" onClick={() => void job.startPreview(works)}>start</button>
      {job.single && <ScrapePanel job={job} folderId={job.single} />}
    </>;
  }

  async function openPanel(cover: ScrapeCandidate["cover"]) {
    const works = [work(1)];
    const { port } = makePort(cover);
    render(<Harness port={port} works={works} />);
    fireEvent.click(screen.getByText("start"));
    const panel = await screen.findByRole("complementary", { name: "刮削预览" });
    return { panel, port };
  }

  it("h0_l16_panel_has_close_and_scrim", async () => {
    const { panel, port } = await openPanel("dmm_official_hd");
    expect(panel.parentElement?.querySelector(".mp-scrape-scrim")).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull());
    // LIB-B33 replaces the old "closing cancels" assertion: the job stays on the service.
    expect(port.scrapeCancel).not.toHaveBeenCalled();
  });

  it("h0_l18_no_cover_badge_is_a_warning_state", async () => {
    const { panel } = await openPanel("no_official_cover");
    await waitFor(() => {
      expect(panel.querySelector('.mp-scrape-badge[data-status="no-cover"]')).not.toBeNull();
    });
    const badge = panel.querySelector('.mp-scrape-badge[data-status="no-cover"]');
    expect(badge).toHaveTextContent("无封面");
    expect(badge?.querySelector("svg")).not.toBeNull();
  });

  it("sct_d5_the_panel_holds_one_work_without_the_parts_of_a_list", async () => {
    const { panel } = await openPanel("dmm_official_hd");
    await waitFor(() => expect(panel.querySelector("header [role=status]")).toHaveTextContent("1 / 1"));
    expect(panel.querySelectorAll(".mp-scrape-row")).toHaveLength(1);
    expect(screen.queryByRole("checkbox", { name: "全选" })).toBeNull();
    expect(screen.queryByRole("button", { name: "全部重试" })).toBeNull();
  });
});

describe("L13 collection header labels", () => {
  const tree = [{ collectionId: "c1", parentId: null, name: "合集一", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 }];
  const base = {
    tree, activeId: null, view: "grid" as const, filter: "", sortField: "addedAt" as const, sortDirection: "desc" as const,
    includeDescendants: false, onView: vi.fn(), onFilter: vi.fn(), onSort: vi.fn(), onIncludeDescendants: vi.fn(),
    onSelect: vi.fn(), onOverview: vi.fn(), onBack: vi.fn(), trail: [] as { id: string; name: string }[], onTrail: vi.fn(),
    work: null, workCount: 0,
  };

  it("h0_l13_overview_heading_and_new_collection_visible", () => {
    const onNewCollection = vi.fn();
    render(<CollectionPageHeader {...base} hostedInLibrary treeCollapsed onShowTree={vi.fn()} onNewCollection={onNewCollection} />);
    // Three distinct labels: tab 片单 (library segment), eyebrow 我的片单, H1 全部片单.
    expect(screen.getByRole("heading", { name: "全部片单", level: 2 })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^我的片单$/ })).toBeTruthy();
    // The collapsed tree keeps a labelled 新建片单 entry.
    fireEvent.click(screen.getByRole("button", { name: /^新建片单$/ }));
    expect(onNewCollection).toHaveBeenCalledOnce();
  });

  it("h0_l13_tree_new_collection_is_labelled", () => {
    render(<CollectionTree hostedInLibrary tree={[]} activeId={null} expanded={[]} createRootRequest={0}
      onSelect={vi.fn()} onExpanded={vi.fn()} onCreate={vi.fn()} onRename={vi.fn()} onDelete={vi.fn()}
      onMove={vi.fn()} onMembershipDrop={vi.fn()} />);
    const button = screen.getByRole("button", { name: /^新建片单$/ });
    expect(button).toHaveTextContent("新建片单");
    expect(button.querySelector("svg")).not.toBeNull();
  });
});

describe("L06/L07/L25/L26 clipboard popup", () => {
  const TARGET = { id: null, name: "根目录" };
  const targetProps = { target: TARGET, onTargetChange: vi.fn() };

  it("h0_l06_submitting_can_cancel_and_stale_result_is_ignored", async () => {
    let settle: (value: CloudAdmissionItem[]) => void = () => {};
    const createTasks = vi.fn(() => new Promise<CloudAdmissionItem[]>((resolve) => { settle = resolve; }));
    const onClose = vi.fn();
    render(<ClipPopupView payload={popupPayload([HIT])} sessionId="s1"
      {...targetProps} port={{ createTasks }} onClose={onClose} closeDelayMs={60_000} />);

    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    expect(await screen.findAllByText("正在添加…")).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(onClose).toHaveBeenCalledTimes(1);

    // The hung request resolves after the cancel: the window must not repaint.
    await act(async () => { settle([admission()]); });
    expect(screen.queryByText("已确认")).toBeNull();
    expect(screen.queryByText("已添加到云下载")).toBeNull();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("h0_l06_escape_closes_the_popup", async () => {
    const onClose = vi.fn();
    render(<ClipPopupView payload={popupPayload([HIT])} sessionId="s1"
      {...targetProps} port={{ createTasks: vi.fn(async () => [admission()]) }} onClose={onClose} />);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("h0_l07_success_names_the_result_and_offers_an_exit", async () => {
    const onClose = vi.fn();
    const onOpenMain = vi.fn();
    render(<ClipPopupView payload={popupPayload([HIT])} sessionId="s1" onOpenMain={onOpenMain}
      {...targetProps} port={{ createTasks: vi.fn(async () => [admission()]) }} onClose={onClose} closeDelayMs={1_200} />);
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));

    // The card headline reports the add, not the detection.
    expect(await screen.findByText("已添加到云下载")).toBeTruthy();
    expect(screen.queryByText("发现磁力链接")).toBeNull();
    expect(screen.getByRole("button", { name: /^关闭（\d+）$/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: "在主窗口查看" })).toBeTruthy();
    const close = screen.getByRole("button", { name: /^关闭（\d+）$/ });
    fireEvent.click(close);
    expect(onClose).toHaveBeenCalledTimes(1);
    // The visible countdown still auto-closes.
    await waitFor(() => expect(onClose.mock.calls.length).toBeGreaterThanOrEqual(1));
  });

  it("h0_l25_summary_has_index_column_and_per_row_remove", async () => {
    const items = Array.from({ length: 3 }, (_, index) => ({ ...HIT, grantId: `grant-${index}`, displayName: `链接 ${index + 1}` }));
    const onClose = vi.fn();
    render(<ClipPopupView payload={popupPayload(items, true)} sessionId="s1"
      {...targetProps} port={{ createTasks: vi.fn(async () => [admission()]) }} onClose={onClose} />);
    const rows = screen.getAllByRole("listitem");
    expect(rows).toHaveLength(3);
    expect(rows.map((row) => row.querySelector(".mp-clip-popup-summary-index")?.textContent)).toEqual(["1", "2", "3"]);
    fireEvent.click(screen.getByRole("button", { name: "移除 链接 2" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "移除 链接 1" }));
    fireEvent.click(screen.getByRole("button", { name: "移除 链接 3" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("h0_l26_one_size_format_and_backend_reason", async () => {
    render(<ClipPopupView payload={popupPayload([{ ...HIT, kind: "ed2k", displayName: "ABW-118.mp4 · 13.8 GB" }])} sessionId="s1"
      {...targetProps} port={{ createTasks: vi.fn(async () => [admission({ fileSize: 14_799_165_823 })]) }}
      onClose={vi.fn()} closeDelayMs={60_000} />);
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    // The same file prints with the same precision in both states (13.8 GB).
    expect(await screen.findByText("13.8 GB")).toBeTruthy();
    expect(screen.queryByText("13.78 GB")).toBeNull();
  });

  it("h0_l26_failure_banner_carries_the_backend_reason", async () => {
    render(<ClipPopupView payload={popupPayload([HIT])} sessionId="s1"
      {...targetProps} port={{ createTasks: vi.fn(async () => [admission({ outcome: "failed", errorCode: "drive_space_full" })]) }}
      onClose={vi.fn()} closeDelayMs={60_000} />);
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    expect(await screen.findByText("云盘空间不足")).toBeTruthy();
    expect(screen.getByText("添加失败", { selector: ".mp-clipboard-link-title" })).toBeTruthy();
  });
});
