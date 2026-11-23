import { expect, it, vi } from "vitest";
import { createQueueHub } from "../../src/ipc/queueHub";
import type { TransferEvent } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

it("shares one upstream connection, caches snapshots, and discards a retired session callback", () => {
  const upstream = port();
  let receive: (event: TransferEvent) => void = () => undefined;
  const stop = vi.fn();
  upstream.subscribe = vi.fn(({ onEvent }) => { receive = onEvent; return stop; });
  const hub = createQueueHub(upstream, "session-1");
  const a = vi.fn();
  const b = vi.fn();
  const releaseA = hub.subscribe({ expectedSessionId: "session-1", onEvent: a });
  receive({ kind: "snapshot", ...snapshot(1, task()) });
  const releaseB = hub.subscribe({ expectedSessionId: "session-1", onEvent: b });
  expect(upstream.subscribe).toHaveBeenCalledTimes(1);
  expect(b).toHaveBeenCalledExactlyOnceWith({ kind: "snapshot", ...snapshot(1, task()) });
  releaseA();
  expect(stop).not.toHaveBeenCalled();
  receive({ kind: "snapshot", ...snapshot(2), sessionId: "other" });
  expect(b).toHaveBeenCalledTimes(1);
  releaseB();
  expect(stop).toHaveBeenCalledTimes(1);
  receive({ kind: "snapshot", ...snapshot(2) });
  expect(b).toHaveBeenCalledTimes(1);
});
