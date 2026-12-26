import { fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { IncompleteWrites } from "../../src/features/library/components/ScrapePanel";
import { ScrapeProgress } from "../../src/features/library/components/ScrapeProgress";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import type { LibraryWorkDetail } from "../../src/domain/library";
import { renderWithSpace } from "./spc-helpers";

function jobWith(error: string): ScrapeJob {
  return {
    ops: [{ opId: "op-1", folderId: "w1", step: "upload", error }],
    works: [],
    rows: [],
    busy: false,
    isWriting: () => false,
    retryOp: vi.fn(),
    discardOp: vi.fn(),
  } as unknown as ScrapeJob;
}

const detail: LibraryWorkDetail = {
  folderId: "one", code: "ABP-123", manualCode: null, title: "示例作品", originalTitle: null,
  releaseDate: "2026-12-01", runtimeMin: 120, rating: 4.2, plot: null, source: "dmm", state: "scraped",
  actors: [], directors: [], tags: [], series: null, studio: null, label: null,
};

it("spc_b04_library_incomplete_write_row_shows_the_space_notice", async () => {
  const job = jobWith("drive_space_full");
  const { openQuota } = renderWithSpace(<IncompleteWrites job={job} />);
  expect(await screen.findByText("云盘空间不足，1 部作品未写入")).toBeVisible();
  expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
  expect(screen.getByRole("button", { name: "放弃" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_library_progress_popover_shows_the_space_notice", async () => {
  const job = {
    ...jobWith("drive_space_full"),
    lookup: { visible: false, running: false, done: 0, total: 0, matched: 0, dropCount: 0 },
    writeProgress: { visible: true, running: false, failed: true, label: "写入未完成 1" },
    progressVisible: true,
    progressLabel: "写入未完成 1",
    progressFailed: true,
    progressRows: [{ folderId: "w1", title: "作品一", state: "failed", opId: "op-1" }],
    retryOp: vi.fn(),
    discardOp: vi.fn(),
    retryAllOps: vi.fn(),
    discardAllOps: vi.fn(),
  } as unknown as ScrapeJob;
  const { openQuota } = renderWithSpace(
    <ScrapeProgress job={job} open onOpenChange={vi.fn()} />,
  );
  expect(screen.getByText("云盘空间不足，1 部作品未写入")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_library_subtitle_row_shows_the_space_notice", async () => {
  const onRetry = vi.fn();
  const { openQuota } = renderWithSpace(
    <MetadataSection
      detail={detail}
      subtitleCount={0}
      subtitleNames={[]}
      subtitleStatus="failed"
      subtitleErrorCode="drive_space_full"
      onRetrySubtitle={onRetry}
      thumbnailUrls={new Map()}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn() }}
      sessionId="session"
      onOpenEntity={vi.fn()}
      onOpenTag={vi.fn()}
    />,
  );
  expect(await screen.findByText("云盘空间不足，字幕未下载")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(onRetry).toHaveBeenCalledTimes(1);
});

it("ui79_the_card_is_one_surface_with_heading_text_and_one_row_of_buttons", () => {
  const job = jobWith("drive_space_full");
  const { openQuota } = renderWithSpace(<IncompleteWrites job={job} folderId="w1" />);
  const card = screen.getByTestId("incomplete-writes");
  expect(card.querySelector(".mp-notice-card, .mp-inline-notice, [role=alert]")).toBeNull();
  const item = card.querySelector(".mp-scrape-incomplete-item")!;
  expect(card.firstElementChild).toHaveTextContent(/^写入未完成$/);
  expect([...item.children].map((part) => part.textContent)).toEqual(["云盘空间不足，1 部作品未写入", "查看空间重试放弃"]);
  const buttons = [...item.lastElementChild!.querySelectorAll("button")];
  expect(buttons.map((button) => button.textContent)).toEqual(["查看空间", "重试", "放弃"]);
  buttons.forEach((button) => fireEvent.click(button));
  expect(openQuota).toHaveBeenCalledTimes(1);
  expect(job.retryOp).toHaveBeenCalledWith("op-1");
  expect(job.discardOp).toHaveBeenCalledWith("op-1");
});

it("spc_b06_library_write_row_rereads_space_once_after_a_refusal", async () => {
  const { refreshSpace } = renderWithSpace(<IncompleteWrites job={jobWith("drive_space_full")} />);
  await screen.findByText("云盘空间不足，1 部作品未写入");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});


it("spc2_8_library_progress_popover_hides_the_generic_error_when_the_space_notice_shows", async () => {
  const job = {
    ...jobWith("drive_space_full"),
    lookup: { visible: false, running: false, done: 0, total: 0, matched: 0, dropCount: 0 },
    writeProgress: { visible: true, running: false, failed: true, label: "写入未完成 1" },
    progressVisible: true,
    progressLabel: "写入未完成 1",
    progressFailed: true,
    progressError: "操作失败，请重试",
    progressRows: [{ folderId: "w1", title: "作品一", state: "failed", opId: "op-1" }],
    retryOp: vi.fn(),
    discardOp: vi.fn(),
    retryAllOps: vi.fn(),
    discardAllOps: vi.fn(),
  } as unknown as ScrapeJob;
  renderWithSpace(<ScrapeProgress job={job} open onOpenChange={vi.fn()} />);
  expect(screen.getByText("云盘空间不足，1 部作品未写入")).toBeVisible();
  expect(screen.queryByText("操作失败，请重试")).toBeNull();
});

it("spc_b06_library_subtitle_row_rereads_space_once_after_a_refusal", async () => {
  const { refreshSpace } = renderWithSpace(
    <MetadataSection
      detail={detail}
      subtitleCount={0}
      subtitleNames={[]}
      subtitleStatus="failed"
      subtitleErrorCode="drive_space_full"
      onRetrySubtitle={vi.fn()}
      thumbnailUrls={new Map()}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn() }}
      sessionId="session"
      onOpenEntity={vi.fn()}
      onOpenTag={vi.fn()}
    />,
  );
  await screen.findByText("云盘空间不足，字幕未下载");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});
