// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EntitySegment } from "../../src/features/library/components/EntitySegment";
import { useActorPhotoRun } from "../../src/features/library/hooks/useActorPhotoRun";
import type { LibraryActorPhotoChange, LibraryPort } from "../../src/domain/library";
import { actorPhotoHost } from "./support/actorPhotoHost";

const SEVEN = { 1: "甲", 2: "乙", 3: "丙", 4: "丁", 5: "戊", 6: "己", 7: "庚" };
const THREE = { 1: "甲", 2: "乙", 3: "丙" };
type Host = ReturnType<typeof actorPhotoHost>;

/** The real hook behind the real segment, so that a case names what the user sees. */
function Segment({ host, query, onChanged }: { host: Host; query: string; onChanged: (changes: readonly LibraryActorPhotoChange[]) => void }) {
  const [missing, setMissing] = useState<number | null>(host.missing);
  const run = useActorPhotoRun({
    port: host.port as unknown as LibraryPort, sessionId: "s", missingPhotos: missing, onChanged, onMissingChange: setMissing,
  });
  return <EntitySegment segment="actors" items={[]} total={0} query={query} sort="count" onQuery={vi.fn()} onSort={vi.fn()}
    loading={false} loaded error="" onRetry={() => {}} thumbnailUrls={new Map()} missingPhotos={missing} actorPhotoRun={run} coverFor={() => undefined}
    onOpen={vi.fn()} onOpenTag={vi.fn()} onRenameTag={vi.fn()} onDeleteTag={vi.fn()} />;
}

const settle = () => act(async () => { await vi.advanceTimersByTimeAsync(0); });
const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const host = async (step: () => void) => { await act(async () => { step(); await vi.advanceTimersByTimeAsync(0); }); };
const fetchButton = () => screen.queryByRole("button", { name: "获取头像" });
const stopButton = () => screen.queryByRole("button", { name: "停止" });
const slotText = () => document.querySelector(".mp-lib-photo-slot")?.textContent ?? "";
const press = async (button: HTMLElement | null) => { fireEvent.click(button!); await settle(); };

async function open(names: Record<number, string>, query = "") {
  const fake = actorPhotoHost(names);
  const onChanged = vi.fn();
  render(<Segment host={fake} query={query} onChanged={onChanged} />);
  await settle();
  return { fake, onChanged };
}

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("Review UI-B U1: the host counts the missing actors, the UI never computes", () => {
  it("a second run after 停止 finds the rest: the button goes and stays away", async () => {
    const { fake } = await open(SEVEN);
    await press(fetchButton());
    await host(() => { for (const id of [1, 2, 3, 4, 5]) fake.store(id); fake.progress(); });
    await press(stopButton());
    await host(() => fake.end("stopped"));
    await wait(2_000);
    expect(fake.missing()).toBe(2);

    await press(fetchButton());
    expect(slotText()).toContain("正在获取头像 0 / 2");
    await host(() => { fake.store(6); fake.store(7); fake.end("done"); });
    expect(slotText()).toBe("找到 2 位");
    await wait(6_000);
    expect(fake.missing()).toBe(0);
    expect(fetchButton()).toBeNull();
  });

  it("a second run after 来源暂时无法访问 finds the rest: the button goes", async () => {
    const { fake } = await open(SEVEN);
    await press(fetchButton());
    await host(() => { for (const id of [1, 2, 3, 4]) fake.store(id); fake.end("failed"); });
    await wait(6_000);
    await press(fetchButton());
    expect(slotText()).toContain("正在获取头像 0 / 3");
    await host(() => { for (const id of [5, 6, 7]) fake.store(id); fake.end("done"); });
    await wait(6_000);
    expect(fetchButton()).toBeNull();
  });

  it("a closed door counts only the actors that are still missing, not those asked without a photo", async () => {
    const { fake } = await open(SEVEN);
    await press(fetchButton());
    await host(() => { fake.store(1); fake.store(2); fake.storeNone(3); fake.storeNone(4); fake.pass(); fake.pass(); fake.pass(); fake.end("done", true); });
    await wait(6_000);
    await press(fetchButton());
    expect(slotText()).toContain("正在获取头像 0 / 3");
    await host(() => { for (const id of [5, 6, 7]) fake.store(id); fake.end("done"); });
    await wait(6_000);
    expect(fetchButton()).toBeNull();
  });

  it("an actor lost to one network failure stays missing: the button comes back after a run that ended done", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    await host(() => { fake.store(1); fake.store(2); fake.pass(); fake.end("done"); });
    await wait(6_000);
    expect(fake.missing()).toBe(1);
    expect(fetchButton()).not.toBeNull();
  });

  it("a run without anything to do (total 0) takes the button away", async () => {
    const { fake } = await open(THREE);
    fake.fillElsewhere();
    await press(fetchButton());
    await host(() => fake.end("done"));
    await wait(6_000);
    expect(fetchButton()).toBeNull();
  });

  it("asks for the whole library with one row, whatever the search text is, and offers nothing before the answer", async () => {
    const { fake } = await open(THREE, "甲");
    let answer: (count: number) => void = () => undefined;
    fake.port.entitiesPage.mockImplementationOnce(() => new Promise((resolve) => {
      answer = (missingPhotos) => resolve({ items: [], nextCursor: null, total: 3, missingPhotos });
    }));
    await press(fetchButton());
    await host(() => { fake.store(1); fake.end("failed"); });
    expect(fake.port.entitiesPage).toHaveBeenCalledWith({ expectedSessionId: "s", kind: "actor", sort: "count", query: null, limit: 1 });
    await wait(6_000);
    expect(fetchButton()).toBeNull();
    await host(() => answer(2));
    expect(fetchButton()).not.toBeNull();
  });
});

describe("Review UI-B U2: 停止 keeps the job until its last event", () => {
  it("a photo that only the last event names still reaches the rows", async () => {
    const { fake, onChanged } = await open(THREE);
    await press(fetchButton());
    fake.store(1);
    await press(stopButton());
    expect(stopButton()).toBeNull();
    await host(() => fake.end("stopped"));
    expect(onChanged).toHaveBeenCalledWith([{ entityId: 1, photoAt: 901 }]);
    expect(slotText()).toBe("获取头像");
  });

  it("offers 获取头像 only when the host has ended the old run, and that start is accepted", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    await press(stopButton());
    await wait(1_500);
    expect(fetchButton()).toBeNull();
    await host(() => fake.end("stopped"));
    await press(fetchButton());
    expect(slotText()).toContain("正在获取头像 0 / 3");
    expect(screen.queryByText("操作失败，请重试")).toBeNull();
  });

  it("offers 获取头像 again after 2 s without a last event, and still takes over the photos of that event", async () => {
    const { fake, onChanged } = await open(THREE);
    await press(fetchButton());
    await press(stopButton());
    await wait(1_900);
    expect(fetchButton()).toBeNull();
    await wait(200);
    expect(fetchButton()).not.toBeNull();
    fake.store(2);
    await host(() => fake.end("stopped"));
    expect(onChanged).toHaveBeenCalledWith([{ entityId: 2, photoAt: 901 }]);
  });

  it("a refused cancel returns to the running state while the job is open", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    fake.port.actorPhotosCancel.mockRejectedValueOnce({ code: "network_failed" });
    await press(stopButton());
    expect(slotText()).toContain("正在获取头像 0 / 3");
    expect(stopButton()).not.toBeNull();
    await host(() => { fake.store(1); fake.end("done"); });
    expect(slotText()).toBe("找到 1 位，2 位稍后再查");
  });

  it("a refused cancel does not bring back a run that has ended meanwhile", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    let refuse: () => void = () => undefined;
    fake.port.actorPhotosCancel.mockImplementationOnce(() => new Promise((_resolve, reject) => { refuse = () => reject({ code: "network_failed" }); }));
    await press(stopButton());
    await host(() => fake.end("stopped"));
    await host(() => refuse());
    expect(stopButton()).toBeNull();
    expect(fetchButton()).not.toBeNull();
    expect(screen.queryByText("操作失败，请重试")).toBeNull();
  });

  it("停止 before the answer of the start cancels the job as soon as its id is known", async () => {
    const { fake } = await open(THREE);
    const start = fake.port.actorPhotosStart.getMockImplementation()!;
    let answer: () => void = () => undefined;
    fake.port.actorPhotosStart.mockImplementationOnce(() => new Promise((resolve) => { answer = () => resolve(start()); }));
    await press(fetchButton());
    await press(stopButton());
    expect(stopButton()).toBeNull();
    expect(fake.port.actorPhotosCancel).not.toHaveBeenCalled();
    await host(() => answer());
    expect(fake.port.actorPhotosCancel).toHaveBeenCalledWith({ expectedSessionId: "s", jobId: "job-1" });
    expect(fetchButton()).toBeNull();
    await host(() => fake.end("stopped"));
    expect(fetchButton()).not.toBeNull();
  });
});

describe("Review UI-B U7: events of the run", () => {
  it("an event that comes before the answer of the start counts", async () => {
    const { fake, onChanged } = await open(THREE);
    const start = fake.port.actorPhotosStart.getMockImplementation()!;
    let answer: () => void = () => undefined;
    fake.port.actorPhotosStart.mockImplementationOnce(async () => {
      const started = await start();
      return new Promise((resolve) => { answer = () => resolve(started); });
    });
    await press(fetchButton());
    await host(() => { fake.store(1); fake.store(2); fake.store(3); fake.end("done"); });
    await host(() => answer());
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(slotText()).toBe("找到 3 位");
  });

  it("an event of another session or another job changes neither the text nor the state", async () => {
    const { fake, onChanged } = await open(THREE);
    await press(fetchButton());
    await host(() => fake.forge({ sessionId: "other", done: 2, state: "done", changed: [{ entityId: 1, photoAt: 5 }] }));
    await host(() => fake.forge({ jobId: "job-0", done: 2, state: "done" }));
    expect(slotText()).toContain("正在获取头像 0 / 3");
    expect(onChanged).not.toHaveBeenCalled();
  });
});

describe("Review UI-B U8 and U13: the end texts", () => {
  it("a closed door that leaves nobody without a photo says 找到 n 位", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    await host(() => { fake.store(1); fake.store(2); fake.store(3); fake.end("done", true); });
    expect(slotText()).toBe("找到 3 位");
  });

  it("the error of a refused start goes after 6 s", async () => {
    const { fake } = await open(THREE);
    fake.port.actorPhotosStart.mockRejectedValueOnce({ code: "request_conflict" });
    await press(fetchButton());
    expect(screen.getByText("操作失败，请重试")).toBeTruthy();
    expect(fetchButton()).not.toBeNull();
    await wait(6_000);
    expect(screen.queryByText("操作失败，请重试")).toBeNull();
  });

  it("a start that fails after 停止 shows no error", async () => {
    const { fake } = await open(THREE);
    let refuse: () => void = () => undefined;
    fake.port.actorPhotosStart.mockImplementationOnce(() => new Promise((_resolve, reject) => { refuse = () => reject({ code: "network_failed" }); }));
    await press(fetchButton());
    await press(stopButton());
    await host(() => refuse());
    expect(screen.queryByText("操作失败，请重试")).toBeNull();
    expect(fetchButton()).not.toBeNull();
  });

  it("lc93_the_end_names_found_none_and_later", async () => {
    const names = Object.fromEntries(Array.from({ length: 16 }, (_, index) => [index + 1, `演员${index + 1}`]));
    const fake = actorPhotoHost(names);
    render(<Segment host={fake} query="" onChanged={vi.fn()} />);
    await settle();
    await press(fetchButton());
    await host(() => {
      fake.store(1);
      fake.storeNone(2);
      fake.storeNone(3);
      for (let id = 4; id <= 16; id += 1) fake.pass();
      fake.end("done");
    });
    expect(slotText()).toBe("找到 1 位，2 位没有照片，13 位稍后再查");
  });
});

describe("Review UI-B V4: the count behind 获取头像 cannot be read", () => {
  /** A run that finds one of three; the next `failures` reads of the count fail. */
  async function endWith(failures: number) {
    const view = await open(THREE);
    await press(fetchButton());
    for (let index = 0; index < failures; index += 1) view.fake.port.entitiesPage.mockRejectedValueOnce({ code: "network_failed" });
    await host(() => { view.fake.store(1); view.fake.end("stopped"); });
    expect(fetchButton()).toBeNull();
    return view;
  }

  it("asks once more after 2 s", async () => {
    const { fake } = await endWith(1);
    await wait(1_900);
    expect(fake.port.entitiesPage).toHaveBeenCalledTimes(1);
    await wait(200);
    expect(fake.port.entitiesPage).toHaveBeenCalledTimes(2);
    await press(fetchButton());
    expect(slotText()).toContain("正在获取头像 0 / 2");
  });

  it("brings the last count back when that fails too, and asks no more", async () => {
    const { fake } = await endWith(2);
    await wait(2_100);
    expect(fetchButton()).not.toBeNull();
    await wait(60_000);
    expect(fake.port.entitiesPage).toHaveBeenCalledTimes(2);
  });

  it("the count from before 停止 is not lost when the 2 s timer and the last event both ask", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    fake.port.entitiesPage.mockRejectedValue({ code: "network_failed" });
    await press(stopButton());
    await wait(2_000);
    await host(() => fake.end("stopped"));
    await wait(2_100);
    expect(fetchButton()).not.toBeNull();
  });
});

describe("Review UI-B V8: the focus moves with the button", () => {
  it("获取头像 → 停止 → 获取头像 for a user at the keyboard", async () => {
    const { fake } = await open(THREE);
    fetchButton()!.focus();
    await press(fetchButton());
    expect(document.activeElement).toBe(stopButton());
    await press(stopButton());
    await host(() => fake.end("stopped"));
    expect(document.activeElement).toBe(fetchButton());
  });

  it("F6 a held Enter does not press the button that takes the place of the first one", async () => {
    await open(THREE);
    fetchButton()!.focus();
    // jsdom does not click on keydown, a browser does it for every repeat that nobody prevents.
    expect(fireEvent.keyDown(fetchButton()!, { key: "Enter" })).toBe(true);
    await press(fetchButton());
    expect(document.activeElement).toBe(stopButton());
    expect(fireEvent.keyDown(stopButton()!, { key: "Enter", repeat: true })).toBe(false);
    expect(fireEvent.keyDown(stopButton()!, { key: "Enter" })).toBe(true);
  });

  it("leaves the focus where the user has put it meanwhile", async () => {
    const { fake } = await open(THREE);
    fetchButton()!.focus();
    await press(fetchButton());
    await press(stopButton());
    const search = screen.getByRole("textbox");
    search.focus();
    await host(() => fake.end("stopped"));
    expect(fetchButton()).not.toBeNull();
    expect(document.activeElement).toBe(search);
  });

  it("takes no focus that was not on the button", async () => {
    const { fake } = await open(THREE);
    await press(fetchButton());
    expect(document.activeElement).toBe(document.body);
    await press(stopButton());
    await host(() => fake.end("stopped"));
    expect(document.activeElement).toBe(document.body);
  });
});


it("lc87_background_run_reports_its_end_once", async () => {
  const fake = actorPhotoHost(THREE);
  const publish = vi.fn();
  function Run({ inView }: { inView: boolean }) {
    const [missing, setMissing] = useState<number | null>(fake.missing);
    const run = useActorPhotoRun({ port: fake.port as unknown as LibraryPort, sessionId: "s", missingPhotos: missing,
      onChanged: () => {}, onMissingChange: setMissing, inView, onPublishFeedback: publish });
    return <button onClick={run.start}>start</button>;
  }
  const view = render(<Run inView />);
  await settle();
  await press(screen.getByText("start"));
  expect(publish).toHaveBeenCalledWith("正在获取头像，可以切换到其他页面", "check");
  view.rerender(<Run inView={false} />);
  await host(() => { fake.store(1); fake.end("done"); });
  expect(publish).toHaveBeenCalledTimes(2);
  expect(publish).toHaveBeenLastCalledWith("找到 1 位，2 位稍后再查", "check");
  expect(fake.port.actorPhotosCancel).not.toHaveBeenCalled();
});
