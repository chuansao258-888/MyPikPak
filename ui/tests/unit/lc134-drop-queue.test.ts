import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useDropQueue, type DropHandleResult, type DropPort, type UploadDroppedEvent } from "../../src/features/uploads";

// LC-134 R4: the other start may end in the moment between "busy" and the wait.
it("lc134_a_drop_that_met_a_busy_start_is_not_forgotten", async () => {
  let answer!: (event: UploadDroppedEvent) => void;
  const dropPort = {
    subscribeUploadDrag: () => () => undefined,
    subscribeUploadDropped: (callback: typeof answer) => { answer = callback; return () => undefined; },
    takeDroppedSources: vi.fn(),
  } as unknown as DropPort;
  let finish!: (result: DropHandleResult) => void;
  const onHandleDrop = vi.fn()
    .mockImplementationOnce(() => new Promise<DropHandleResult>((resolve) => { finish = resolve; }))
    .mockResolvedValue("handled");
  const { result } = renderHook(() => useDropQueue({
    sessionId: "s1", dropPort, onStartNotice: () => 1, onWithdrawNotice: vi.fn(), onHandleDrop,
  }));

  act(() => result.current.claimDrop("tok", { id: "f1", name: "目录" }));
  act(() => answer({ dropId: "d1", dropToken: "tok" }));
  act(() => result.current.notifyIdle());
  await act(async () => { finish("busy"); });

  expect(onHandleDrop).toHaveBeenCalledTimes(2);
  expect(onHandleDrop).toHaveBeenLastCalledWith({ dropId: "d1", dropToken: "tok" }, { id: "f1", name: "目录" }, 1);
});
