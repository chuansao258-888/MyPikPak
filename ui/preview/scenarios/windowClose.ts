import type { CloseRequest, WindowClosePort } from "../../src/domain/windowClose";

export function createSyntheticWindowClosePort() {
  const listeners = new Set<(request: CloseRequest) => void>();
  const calls = { ack: [] as number[], confirm: [] as number[], cancel: [] as number[] };
  let generation = 0;
  const port: WindowClosePort = {
    subscribe(onRequest) { listeners.add(onRequest); return () => listeners.delete(onRequest); },
    async ack(value) { calls.ack.push(value); },
    async confirm(value) { calls.confirm.push(value); },
    async cancel(value) { calls.cancel.push(value); },
  };
  return {
    port,
    calls,
    trigger(activeCount = 1) {
      generation += 1;
      const request = { generation, activeCount };
      listeners.forEach((listener) => listener(request));
      return request;
    },
  };
}
