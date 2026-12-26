import { act, fireEvent, renderHook, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { IncompleteWrites } from "../../src/features/library/components/ScrapePanel";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import type { ScrapeJob } from "../../src/features/library/scrapeJob";
import { driveSpaceCode } from "../../src/domain/driveSpace";
import type { LibraryPort, LibraryWorkDetail } from "../../src/domain/library";
import { useScrapeJob } from "./support/scrapeJob";
import { renderWithSpace } from "./spc-helpers";

function jobWith(error: string): ScrapeJob {
  return {
    unfinished: [{ opId: "op-1", folderId: "w1", step: "upload", error }],
    rows: [],
    writes: new Map(),
    busy: false,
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
  const { openQuota } = renderWithSpace(<IncompleteWrites job={job} folderId="w1" />);
  expect(await screen.findByText("云盘空间不足，1 部作品未写入")).toBeVisible();
  expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
  expect(screen.getByRole("button", { name: "放弃" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_the_page_gets_every_unfinished_write_with_its_code_and_retries_or_discards_all", async () => {
  const list = [
    { opId: "op-1", folderId: "w1", step: "upload" as const, error: "drive_space_full" },
    { opId: "op-2", folderId: "w2", step: "organize" as const, error: null },
  ];
  const port = {
    onScrapeProgress: async () => () => undefined,
    onWriteProgress: async () => () => undefined,
    writeOpsList: vi.fn(async () => list),
    writeRetry: vi.fn(async () => undefined),
    writeDiscard: vi.fn(async () => undefined),
  } as unknown as LibraryPort;
  const { result } = renderHook(() => useScrapeJob(port, "session", async () => undefined));
  await waitFor(() => expect(result.current.unfinished).toHaveLength(2));
  expect(result.current.unfinished.map((op) => driveSpaceCode(op.error))).toEqual(["drive_space_full", null]);
  await act(async () => { await result.current.retryAllOps(); });
  expect(vi.mocked(port.writeRetry).mock.calls.map(([input]) => input.opId)).toEqual(["op-1", "op-2"]);
  expect(result.current.unfinished, "the core still lists them").toHaveLength(2);
  expect(result.current.busy).toBe(false);
  await act(async () => { await result.current.discardAllOps(); });
  expect(vi.mocked(port.writeDiscard).mock.calls.map(([input]) => input.opId)).toEqual(["op-1", "op-2"]);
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
  const { refreshSpace } = renderWithSpace(<IncompleteWrites job={jobWith("drive_space_full")} folderId="w1" />);
  await screen.findByText("云盘空间不足，1 部作品未写入");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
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
