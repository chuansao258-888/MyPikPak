import {
  applyTransferEvent,
  createInitialTransfersState,
  parseTransferSnapshot,
  routeTransferStreamEvent,
  type TransferPort,
  type TransferPortError,
  type TransfersState,
} from "../features/transfers";

type Listener = Parameters<TransferPort["subscribe"]>[0];

/**
 * One window-level `transfer_subscribe` connection shared by the transfer page
 * and the floating bubble; the port shape is unchanged, so the hub is a drop-in.
 */
export function createQueueHub(
  upstream: TransferPort,
  sessionId: string,
  onResyncRequired?: () => void,
): TransferPort {
  const listeners = new Set<Listener>();
  let state: TransfersState = createInitialTransfersState(sessionId);
  let stop: (() => void) | undefined;
  let generation = 0;
  let syncFailed = false;

  const connect = () => {
    stop?.();
    syncFailed = false;
    const current = ++generation;
    const report = (error: TransferPortError) => {
      if (generation !== current) return;
      syncFailed = true;
      for (const listener of listeners) listener.onError?.(error);
    };
    stop = upstream.subscribe({
      expectedSessionId: sessionId,
      onEvent(raw) {
        if (generation !== current) return;
        routeTransferStreamEvent(raw, sessionId, {
          onInvalid: report,
          onFolderEvent: (event) => {
            for (const listener of listeners) listener.onEvent(event);
          },
          onResync: (neededRevision) => {
            onResyncRequired?.();
            if (state.revision >= 0 && neededRevision <= state.revision) return;
            void upstream.getSnapshot({ expectedSessionId: sessionId }).then((snapshot) => {
              if (generation !== current) return;
              const parsed = parseTransferSnapshot(snapshot);
              if (!parsed || parsed.sessionId !== sessionId || parsed.revision < neededRevision) {
                report({ code: "transfer_sync_failed", messageKey: "transfer.sync_failed", retry: "manual" });
                return;
              }
              state = applyTransferEvent(state, { kind: "snapshot", ...parsed }).state;
              for (const listener of listeners) listener.onEvent({ kind: "snapshot", ...parsed });
            }, report);
          },
          onTaskEvent: (event) => {
            const next = applyTransferEvent(state, event).state;
            if (next === state) return;
            state = next;
            for (const listener of listeners) listener.onEvent(event);
          },
        });
      },
      onError: report,
    });
  };

  return {
    ...upstream,
    subscribe(listener) {
      if (listener.expectedSessionId !== sessionId) return () => undefined;
      listeners.add(listener);
      if (state.revision >= 0) {
        listener.onEvent({ kind: "snapshot", sessionId, revision: state.revision, tasks: state.tasks });
      }
      if (!stop || syncFailed) connect();
      return () => {
        listeners.delete(listener);
        if (listeners.size > 0) return;
        generation += 1;
        stop?.();
        stop = undefined;
        state = createInitialTransfersState(sessionId);
      };
    },
  };
}
