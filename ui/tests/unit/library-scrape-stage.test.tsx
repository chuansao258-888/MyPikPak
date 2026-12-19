// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, ScrapeProgress } from "../../src/domain/library";
import { useScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";

afterEach(cleanup);

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "unscraped", visible: true,
  code: "ABF-017", manualCode: null, title: "Prestige 示例", releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});

describe("FB-05 per-item stage progress", () => {
  it("shows metadata stage, cover stage, then the terminal timeout/not-found state", async () => {
    const works = [work("w1"), work("w2")];
    let emit: ((event: unknown) => void) | undefined;
    const port = {
      onScrapeProgress: vi.fn(async (handler: (event: ScrapeProgress) => void) => {
        emit = handler as (event: unknown) => void;
        return () => undefined;
      }),
      onWriteProgress: vi.fn(async () => () => undefined),
      writeOpsList: vi.fn(async () => []),
      scrapePreview: vi.fn(async () => ({ jobId: "job-1" })),
      scrapeCancel: vi.fn(async () => undefined),
      scrapeCommit: vi.fn(async () => ({ opIds: [] })),
      writeRetry: vi.fn(async () => undefined),
      writeDiscard: vi.fn(async () => undefined),
    } as unknown as LibraryPort;

    function Harness() {
      const job = useScrapeJob(port, "s", () => Promise.resolve(), works);
      return <>
        <button type="button" onClick={() => void job.startPreview(works)}>start</button>
        {job.open && <ScrapePanel job={job} />}
      </>;
    }
    render(<Harness />);
    fireEvent.click(screen.getByText("start"));
    await waitFor(() => expect(screen.getAllByText("正在查询元数据 1/2")).toHaveLength(2));
    await waitFor(() => expect(port.scrapePreview).toHaveBeenCalled());
    await act(async () => { await Promise.resolve(); });

    act(() => {
      emit?.({ sessionId: "s", jobId: "job-1", folderId: "w1", stage: "cover" });
    });
    await waitFor(() => expect(screen.getByText("正在匹配封面 2/2")).toBeInTheDocument());
    expect(screen.getAllByText("正在查询元数据 1/2")).toHaveLength(1);

    act(() => {
      emit?.({ sessionId: "s", jobId: "job-1", folderId: "w1", outcome: { kind: "failed", value: "timeout" } });
      emit?.({ sessionId: "s", jobId: "job-1", folderId: "w2", outcome: { kind: "not_found" } });
    });
    await waitFor(() => {
      expect(screen.getByText("超时")).toBeInTheDocument();
      expect(screen.getByText("未找到匹配")).toBeInTheDocument();
    });
  });
});
