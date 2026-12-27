// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { LibraryCandidatePictures, LibraryWorkLength, ScrapeCandidate } from "../../src/domain/library";
import type { PreviewRow, ScrapeJob } from "../../src/features/library/scrapeJob";
import { CandidateDialog, type CandidateDialogPort } from "../../src/features/library/components/CandidateDialog";
import { ScrapeRow } from "../../src/features/library/components/ScrapeRow";

afterEach(cleanup);

const candidate = (candidateId: string, runtimeMin: number | null, title = `作品 ${candidateId}`): ScrapeCandidate => ({
  candidateId, title, maker: `厂商 ${candidateId}`, releaseDate: "2024-03-15", runtimeMin,
  performers: ["演员甲"], cover: "no_official_cover", tags: 0, actors: 0, directors: 0, fields: [],
});

const TWO = [candidate("one", 121, "版本一"), candidate("two", 98, "版本二")];

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

function portOf(pictures: LibraryCandidatePictures["pictures"], minutes: number | null): CandidateDialogPort {
  return {
    candidatePictures: vi.fn(async () => ({ pictures })),
    workLength: vi.fn(async () => ({ minutes })),
  };
}

function view(props: Partial<Parameters<typeof CandidateDialog>[0]> = {}) {
  const onClose = props.onClose ?? vi.fn();
  const onChoose = props.onChoose ?? vi.fn();
  const result = render(<CandidateDialog
    open
    sessionId="session"
    jobId="job"
    folderId="folder"
    code="ABC-123"
    candidates={TWO}
    port={portOf([], null)}
    onClose={onClose}
    onChoose={onChoose}
    {...props}
  />);
  return { ...result, onClose, onChoose };
}

it("lc84_r6_dialog_opens_before_the_covers", async () => {
  const pictures = deferred<LibraryCandidatePictures>();
  const length = deferred<LibraryWorkLength>();
  const port: CandidateDialogPort = {
    candidatePictures: vi.fn(() => pictures.promise),
    workLength: vi.fn(() => length.promise),
  };
  view({ port });

  const dialog = screen.getByRole("dialog", { name: "ABC-123 有 2 部作品，选哪部？" });
  expect(dialog).toBeVisible();
  expect(port.candidatePictures).toHaveBeenCalledWith({ expectedSessionId: "session", jobId: "job", folderId: "folder" });
  expect(port.workLength).toHaveBeenCalledWith({ expectedSessionId: "session", folderId: "folder" });
  expect(screen.getAllByRole("radio")).toHaveLength(2);
  expect(screen.getAllByRole("radio").every((radio) => radio.getAttribute("aria-checked") === "false")).toBe(true);
  expect(dialog.querySelectorAll(".mp-candidate-cover-placeholder")).toHaveLength(2);
  expect(screen.queryByText(/本片时长：/)).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "用这部" })).toBeDisabled();

  const picture = "data:image/svg+xml,%3Csvg%2F%3E";
  await act(async () => {
    pictures.resolve({ pictures: [{ candidateId: "one", url: picture }, { candidateId: "two", url: null }] });
    await Promise.resolve();
  });
  const radios = screen.getAllByRole("radio");
  expect(radios[0]!.querySelector("img")).toHaveAttribute("src", picture);
  expect(radios[1]!.querySelector("img")).toBeNull();

  await act(async () => {
    length.resolve({ minutes: 121 });
    await Promise.resolve();
  });
  expect(screen.getByText("本片时长：121 分钟")).toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("lc84_r6_nearest_length_is_marked_and_chosen", async () => {
  const candidates = [candidate("far", 98), candidate("near", 121)];
  view({ candidates, port: portOf([], 124) });

  expect(await screen.findByText("本片时长：124 分钟")).toBeInTheDocument();
  const near = screen.getByRole("radio", { name: /作品 near/ });
  const far = screen.getByRole("radio", { name: /作品 far/ });
  expect(within(near).getByText("时长最接近")).toBeInTheDocument();
  expect(within(far).queryByText("时长最接近")).not.toBeInTheDocument();
  expect(near).toHaveAttribute("aria-checked", "true");
  expect(far).toHaveAttribute("aria-checked", "false");
  expect(screen.getByRole("button", { name: "用这部" })).toBeEnabled();
});

it("lc84_r6_no_mark_without_a_length_or_with_two_equal_ones", async () => {
  const equal = [candidate("one", 118), candidate("two", 124)];
  const first = view({ candidates: equal, port: portOf([], 121) });
  expect(await screen.findByText("本片时长：121 分钟")).toBeInTheDocument();
  expect(screen.queryByText("时长最接近")).not.toBeInTheDocument();
  expect(screen.getAllByRole("radio").every((radio) => radio.getAttribute("aria-checked") === "false")).toBe(true);
  expect(screen.getByRole("button", { name: "用这部" })).toBeDisabled();
  first.unmount();

  const unknown = view({ candidates: TWO, port: portOf([], null) });
  expect(screen.queryByText(/本片时长：/)).not.toBeInTheDocument();
  expect(screen.queryByText("时长最接近")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "用这部" })).toBeDisabled();
  unknown.unmount();

  view({ candidates: [candidate("one", 115), candidate("two", 127)], port: portOf([], 121) });
  await screen.findByText("本片时长：121 分钟");
  expect(screen.queryByText("时长最接近")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "用这部" })).toBeDisabled();
});

it("lc84_r6_choose_hands_over_the_candidate", () => {
  const { onChoose } = view({ port: portOf([], null) });
  const second = screen.getByRole("radio", { name: /版本二/ });
  fireEvent.click(second);
  expect(second).toHaveAttribute("aria-checked", "true");
  expect(screen.getByRole("button", { name: "用这部" })).toBeEnabled();
  fireEvent.click(screen.getByRole("button", { name: "用这部" }));
  expect(onChoose).toHaveBeenCalledOnce();
  expect(onChoose).toHaveBeenCalledWith(TWO[1]);
});

it("lc84_r6_none_of_them_writes_nothing", () => {
  const leaveOut = vi.fn();
  const row: PreviewRow = {
    work: {
      folderId: "work-1", rootId: "root", state: "unscraped", visible: true, code: "ABC-123",
      manualCode: null, title: "示例", releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0,
    },
    attempt: 1,
    outcome: { kind: "ambiguous", value: TWO },
    checked: false,
  };
  const job = {
    busy: false, overwrite: false, eligible: () => false, leaveOut, chooseCandidate: vi.fn(), retryPreview: vi.fn(), check: vi.fn(),
  } as unknown as ScrapeJob;
  render(<ScrapeRow row={row} job={job} />);

  fireEvent.click(screen.getByRole("button", { name: "选择作品" }));
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "都不是，不写入" }));
  expect(leaveOut).toHaveBeenCalledOnce();
  expect(leaveOut).toHaveBeenCalledWith("work-1");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

it("lc84_r6_late_answers_of_another_work_are_dropped", async () => {
  const calls = new Map<string, { pictures: ReturnType<typeof deferred<LibraryCandidatePictures>>; length: ReturnType<typeof deferred<LibraryWorkLength>> }>();
  const callFor = (folderId: string) => {
    let item = calls.get(folderId);
    if (!item) {
      item = { pictures: deferred<LibraryCandidatePictures>(), length: deferred<LibraryWorkLength>() };
      calls.set(folderId, item);
    }
    return item;
  };
  const port: CandidateDialogPort = {
    candidatePictures: vi.fn(({ folderId }) => callFor(folderId).pictures.promise),
    workLength: vi.fn(({ folderId }) => callFor(folderId).length.promise),
  };
  const first = view({ folderId: "a", code: "AAA-001", candidates: [candidate("a", 100)], port });
  await waitFor(() => expect(port.candidatePictures).toHaveBeenCalledWith(expect.objectContaining({ folderId: "a" })));

  first.rerender(<CandidateDialog
    open
    sessionId="session"
    jobId="job"
    folderId="b"
    code="BBB-002"
    candidates={[candidate("b", 121)]}
    port={port}
    onClose={vi.fn()}
    onChoose={vi.fn()}
  />);
  await waitFor(() => expect(port.candidatePictures).toHaveBeenCalledWith(expect.objectContaining({ folderId: "b" })));

  await act(async () => {
    callFor("a").pictures.resolve({ pictures: [{ candidateId: "a", url: "data:image/svg+xml,%3Csvg%20id%3D%22old%22%2F%3E" }] });
    callFor("a").length.resolve({ minutes: 60 });
    await Promise.resolve();
  });
  expect(screen.getByRole("dialog", { name: "BBB-002 有 1 部作品，选哪部？" })).toBeInTheDocument();
  expect(screen.queryByText("本片时长：60 分钟")).not.toBeInTheDocument();
  expect(document.querySelector('img[src*="old"]')).toBeNull();

  await act(async () => {
    callFor("b").pictures.resolve({ pictures: [{ candidateId: "b", url: "data:image/svg+xml,%3Csvg%20id%3D%22new%22%2F%3E" }] });
    callFor("b").length.resolve({ minutes: 121 });
    await Promise.resolve();
  });
  expect(screen.getByText("本片时长：121 分钟")).toBeInTheDocument();
  expect(document.querySelector('img[src*="new"]')).not.toBeNull();

  first.rerender(<CandidateDialog
    open
    sessionId="session"
    jobId="job"
    folderId="c"
    code="CCC-003"
    candidates={[candidate("c", 121)]}
    port={port}
    onClose={vi.fn()}
    onChoose={vi.fn()}
  />);
  await waitFor(() => expect(port.candidatePictures).toHaveBeenCalledWith(expect.objectContaining({ folderId: "c" })));
  first.rerender(<CandidateDialog
    open={false}
    sessionId="session"
    jobId="job"
    folderId="c"
    code="CCC-003"
    candidates={[candidate("c", 121)]}
    port={port}
    onClose={vi.fn()}
    onChoose={vi.fn()}
  />);
  await act(async () => {
    callFor("c").pictures.resolve({ pictures: [{ candidateId: "c", url: "data:image/svg+xml,%3Csvg%20id%3D%22closed%22%2F%3E" }] });
    callFor("c").length.resolve({ minutes: 77 });
    await Promise.resolve();
  });
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

it("lc84_r6_keys", async () => {
  const user = userEvent.setup();
  const originView = render(<button type="button">选择作品</button>);
  const origin = screen.getByRole("button", { name: "选择作品" });
  vi.spyOn(origin, "getBoundingClientRect").mockReturnValue({
    x: 0, y: 0, top: 0, left: 0, right: 80, bottom: 32, width: 80, height: 32, toJSON: () => ({}),
  });
  const onChoose = vi.fn();
  function Harness() {
    const [open, setOpen] = useState(true);
    return <CandidateDialog
      open={open}
      sessionId="session"
      jobId="job"
      folderId="folder"
      code="ABC-123"
      candidates={TWO}
      port={portOf([], 121)}
      originElement={origin}
      onClose={() => setOpen(false)}
      onChoose={onChoose}
    />;
  }
  const dialogView = render(<Harness />);
  expect(await screen.findByText("本片时长：121 分钟")).toBeInTheDocument();
  const [first, second] = screen.getAllByRole("radio");
  expect(first).toHaveAttribute("aria-checked", "true");
  const confirm = screen.getByRole("button", { name: "用这部" });
  confirm.focus();
  await user.keyboard("{ArrowDown}");
  expect(second).toHaveAttribute("aria-checked", "true");
  expect(second).toHaveFocus();
  await user.keyboard("{ArrowUp}");
  expect(first).toHaveAttribute("aria-checked", "true");
  expect(first).toHaveFocus();

  confirm.focus();
  await user.keyboard("{Enter}");
  expect(onChoose).toHaveBeenCalledOnce();
  expect(onChoose).toHaveBeenCalledWith(TWO[0]);

  await user.keyboard("{Escape}");
  await waitFor(() => expect(origin).toHaveFocus());
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  dialogView.unmount();
  originView.unmount();
});
