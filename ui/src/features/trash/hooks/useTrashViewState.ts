import { useCallback, useEffect, useRef, useState } from "react";
import { useSessionChangedNotice } from "../../../components/useSessionChangedNotice";
import { beginTrashRefresh, beginTrashRetryInitial, createInitialTrashState, hydrateTrashSnapshot, settleTrashRequest } from "../state/reducer";
import type {
  BatchPanelState,
  ConfirmState,
  MissingParentNotice,
  TrashActionKind,
  TrashPort,
  TrashState,
} from "../state/types";
import type { DrivePortError } from "../../../domain/drive";
import type { DriveSpaceCode } from "../../../domain/driveSpace";

export interface TrashViewStateArgs {
  sessionId: string;
  trashPort: TrashPort;
  canList: boolean;
  /** TRH-B01: keep-alive activation; going active again re-requests page 1 in place. */
  active: boolean;
  /** TRH-B01: sidebar re-clicks while already active raise this signal. */
  refreshSignal: number;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onContentRevision?: () => void;
  onPublishFeedback?: (message: string) => void;
  onPublishError?: (message: string) => void;
  onClearError?: () => void;
  initialSnapshot?: import("../state/types").TrashListOutput | null;
}

/** Page state, cross-cutting refs and the session/list-fetch side effects (moved verbatim from TrashPage.tsx). */
export function useTrashViewState({
  sessionId,
  trashPort,
  canList,
  active,
  refreshSignal,
  onSessionChanged,
  onContentRevision,
  onPublishFeedback,
  onPublishError,
  onClearError,
  initialSnapshot,
}: TrashViewStateArgs) {
  const [viewState, setViewState] = useState<{
    trash: TrashState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    trash: initialSnapshot ? hydrateTrashSnapshot(createInitialTrashState(sessionId), initialSnapshot) : createInitialTrashState(sessionId),
    sessionChangedError: null,
  }));
  const state = viewState.trash;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const [missingParent, setMissingParent] = useState<MissingParentNotice | null>(null);
  const [repick, setRepick] = useState<MissingParentNotice | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [batch, setBatch] = useState<BatchPanelState | null>(null);
  const [spaceRefusal, setSpaceRefusal] = useState<DriveSpaceCode | null>(null);
  const mountedRef = useRef(true);
  const trashPortRef = useRef(trashPort);
  trashPortRef.current = trashPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onContentRevisionRef = useRef(onContentRevision);
  onContentRevisionRef.current = onContentRevision;
  const lastExecutedScopeRef = useRef<string | null>(null);
  const prefetchedSnapshotConsumedRef = useRef(initialSnapshot != null);
  const lastSessionPropRef = useRef<string>(sessionId);
  const lastActionRef = useRef<{ kind: TrashActionKind; ids: string[]; targetFolderId: string | null; origin: HTMLElement | null } | null>(null);
  const lastRestoreTargetRef = useRef<string | null>(null);
  const suppressedSelfChangesRef = useRef(0);
  const noteSelfChange = useCallback(() => {
    suppressedSelfChangesRef.current += 1;
  }, []);

  const canRestore = Boolean(trashPort.restore);
  const canDelete = Boolean(trashPort.issueConfirmation && trashPort.deletePermanently);
  const canEmpty = Boolean(trashPort.issueConfirmation && trashPort.empty);

  const updateTrash = useCallback((updater: (prev: TrashState) => TrashState) => {
    setViewState((prev) => {
      const next = updater(prev.trash);
      return next === prev.trash ? prev : { ...prev, trash: next };
    });
  }, []);

  const showToast = useCallback((message: string) => {
    onPublishFeedback?.(message);
  }, [onPublishFeedback]);
  const showError = useCallback((message: string) => {
    onPublishError?.(message);
  }, [onPublishError]);
  const clearError = useCallback(() => {
    onClearError?.();
  }, [onClearError]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Reset if sessionId prop changes cleanly (TrashPage is keyed by sessionId, defensive fallback)
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) {
      return;
    }
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    prefetchedSnapshotConsumedRef.current = false;
    setViewState({
      trash: createInitialTrashState(sessionId),
      sessionChangedError: null,
    });
    setMissingParent(null);
    setRepick(null);
    setConfirm(null);
    setBatch(null);
    setSpaceRefusal(null);
  }, [sessionId]);

  useSessionChangedNotice(
    viewState.sessionChangedError,
    state.requestEpoch,
    state.sessionId,
    sessionId,
    onSessionChangedRef,
  );

  // STU-B04 / AUD-R06: paint the persisted first page before any server request.
  // Hydration queues exactly one silent rediscover; it is never replaced by a
  // clearing retry-initial, and a late prefetch may not overwrite settled rows.
  // A missing or failed snapshot falls back to the ordinary loading read.
  useEffect(() => {
    if (!canList) {
      return;
    }
    if (initialSnapshot) {
      if (prefetchedSnapshotConsumedRef.current) {
        return;
      }
      prefetchedSnapshotConsumedRef.current = true;
      updateTrash((prev) =>
        prev.loadStatus === "hydrating" && prev.inFlight === null
          ? hydrateTrashSnapshot(prev, initialSnapshot)
          : prev,
      );
      return;
    }
    let cancelled = false;
    const boot = async () => {
      const loadSnapshot = trashPortRef.current.loadSnapshot;
      if (loadSnapshot) {
        try {
          const snapshot = await loadSnapshot({ expectedSessionId: sessionId });
          if (cancelled) {
            return;
          }
          if (snapshot) {
            updateTrash((prev) =>
              prev.loadStatus === "hydrating" && prev.inFlight === null
                ? hydrateTrashSnapshot(prev, snapshot)
                : prev,
            );
            return;
          }
        } catch {
          if (cancelled) {
            return;
          }
          // Snapshot is a best-effort paint; fall through to the server read.
        }
      }
      if (!cancelled) {
        updateTrash((prev) => {
          if (prev.inFlight !== null) {
            return prev;
          }
          return prev.loadStatus === "hydrating" || prev.loadStatus === "error"
            ? beginTrashRetryInitial(prev)
            : beginTrashRefresh(prev, true);
        });
      }
    };
    void boot();
    return () => {
      cancelled = true;
    };
  }, [sessionId, canList, updateTrash, initialSnapshot]);

  // TRH-B01: the mounted shell keeps rows while hidden; becoming active again
  // (or a re-click while active) re-requests page 1 in place. The first active
  // mount already carries the loading initial request.
  const activationRef = useRef<{ active: boolean; refreshSignal: number } | null>(null);
  useEffect(() => {
    const previous = activationRef.current;
    activationRef.current = { active, refreshSignal };
    if (!active || !canList || !previous) {
      return;
    }
    if (!previous.active || previous.refreshSignal !== refreshSignal) {
      updateTrash(beginTrashRefresh);
    }
  }, [active, refreshSignal, canList, updateTrash]);

  // CLI-R13: silently reload page 1 when the trash changes outside this page.
  useEffect(() => {
    if (!canList || !trashPortRef.current.subscribeChanges) {
      return;
    }
    return trashPortRef.current.subscribeChanges({ expectedSessionId: sessionId }, () => {
      if (!mountedRef.current) {
        return;
      }
      if (suppressedSelfChangesRef.current > 0) {
        suppressedSelfChangesRef.current -= 1;
        return;
      }
      updateTrash((prev) => beginTrashRefresh(prev, true));
    });
  }, [sessionId, canList, updateTrash]);

  // Execute the active inFlight request exactly once per scope key
  useEffect(() => {
    const scope = state.inFlight;
    if (!scope || !canList || scope.sessionId !== sessionId) {
      return;
    }
    const scopeKey = `${scope.sessionId}|${scope.epoch}|${scope.cursor ?? ""}|${scope.kind}|${scope.rediscover ? 1 : 0}`;
    if (lastExecutedScopeRef.current === scopeKey) {
      return;
    }
    lastExecutedScopeRef.current = scopeKey;

    const applyOutcome = (
      outcome: { ok: true; data: unknown } | { ok: false; error: unknown },
    ) => {
      if (!mountedRef.current) {
        return;
      }
      setViewState((prev) => {
        const settled = settleTrashRequest(prev.trash, scope, outcome);
        if (settled.state === prev.trash && !settled.notifySessionChanged) {
          return prev;
        }
        return {
          trash: settled.state,
          sessionChangedError:
            settled.notifySessionChanged && settled.state.error
              ? { error: settled.state.error, epoch: scope.epoch }
              : null,
        };
      });
    };

    trashPortRef.current
      .list({ cursor: scope.cursor ?? null, expectedSessionId: sessionId, rediscover: scope.rediscover })
      .then(
        (output) => applyOutcome({ ok: true, data: output }),
        (error: unknown) => applyOutcome({ ok: false, error }),
      );
  }, [state.inFlight, state.requestEpoch, sessionId, canList]);

  return {
    viewState,
    state,
    page,
    tail,
    missingParent,
    setMissingParent,
    repick,
    setRepick,
    confirm,
    setConfirm,
    batch,
    setBatch,
    spaceRefusal,
    setSpaceRefusal,
    mountedRef,
    trashPortRef,
    onSessionChangedRef,
    onContentRevisionRef,
    lastActionRef,
    lastRestoreTargetRef,
    noteSelfChange,
    canRestore,
    canDelete,
    canEmpty,
    updateTrash,
    showToast,
    showError,
    clearError,
  };
}
