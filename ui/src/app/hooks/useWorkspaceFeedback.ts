import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import type { IconName } from "../../components";
import type { DriveEntry, DrivePort, DrivePortError } from "../../features/files";
import type { ViewerHostAction } from "../../features/viewer";
import {
  mapIpcHostActionToUi,
  type WorkspaceFeedbackEvent,
  type WorkspacePlaybackPort,
} from "../../ipc/playbackAdapter";
import { sendPlaybackTimelineMark } from "../../ipc/playbackTimeline";
import { zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

export interface HostActionRequest {
  token: number;
  action: ViewerHostAction;
  entry: DriveEntry;
}

/** M8-R98b-2: the UI-side safety clear for the clicked row's spinner when no
 *  host open outcome (revealed/failed/timeout) arrives. */
export const MEDIA_OPENING_SAFETY_MS = 8_000;

/** M8-R98b-2: only video/audio opens get the list spinner (image/text
 *  viewers keep their own reveal path). */
export function isPlayerMediaCategory(category?: string): boolean {
  return category === "video" || category === "audio";
}

export interface UseWorkspaceFeedbackOptions {
  sessionId: string | undefined;
  activeSessionIdRef: RefObject<string | null>;
  workspacePlayback?: WorkspacePlaybackPort;
  drivePort: DrivePort;
  setActivePage: (page: AppRoute) => void;
  onShare: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onDownload: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  publishFeedback: (message: string, icon?: IconName) => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onContentChanged?: () => void;
}

function mapDetailToDriveEntry(detail: {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveEntry["category"];
  sizeBytes: number | null;
  modifiedAt: string | null;
  starred: boolean;
}): DriveEntry {
  return {
    id: detail.id,
    name: detail.name,
    kind: detail.kind,
    category: detail.category,
    sizeBytes: detail.sizeBytes,
    modifiedAt: detail.modifiedAt,
    starred: detail.starred,
  };
}

export function useWorkspaceFeedback({
  sessionId,
  activeSessionIdRef,
  workspacePlayback,
  drivePort,
  setActivePage,
  onShare,
  onDownload,
  publishFeedback,
  onSessionChanged,
  onContentChanged,
}: UseWorkspaceFeedbackOptions) {
  const [hostActionRequest, setHostActionRequest] = useState<HostActionRequest | null>(null);
  const [historyReloadToken, setHistoryReloadToken] = useState(0);
  // M8-R98b-2: entries whose player open has been clicked but not yet
  // revealed/failed/timed out; FileCard/FileRow render the spinner for them.
  const [openingEntryIds, setOpeningEntryIds] = useState<ReadonlySet<string>>(() => new Set());
  const openingTimersRef = useRef<Map<string, number>>(new Map());

  const clearOpeningEntry = useCallback((entryId: string) => {
    const timer = openingTimersRef.current.get(entryId);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      openingTimersRef.current.delete(entryId);
    }
    setOpeningEntryIds((prev) => {
      if (!prev.has(entryId)) return prev;
      const next = new Set(prev);
      next.delete(entryId);
      return next;
    });
  }, []);

  const markOpeningEntry = useCallback((entryId: string) => {
    setOpeningEntryIds((prev) => {
      if (prev.has(entryId)) return prev;
      const next = new Set(prev);
      next.add(entryId);
      return next;
    });
    if (!openingTimersRef.current.has(entryId)) {
      openingTimersRef.current.set(
        entryId,
        window.setTimeout(() => clearOpeningEntry(entryId), MEDIA_OPENING_SAFETY_MS),
      );
    }
  }, [clearOpeningEntry]);

  const tokenRef = useRef(0);
  const openRequestTokenRef = useRef(0);
  const pendingOpenRef = useRef<{
    entryId: string;
    sessionId: string;
    token: number;
    promise: Promise<void>;
  } | null>(null);
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const onShareRef = useRef(onShare);
  onShareRef.current = onShare;
  const onDownloadRef = useRef(onDownload);
  onDownloadRef.current = onDownload;
  const publishRef = useRef(publishFeedback);
  publishRef.current = publishFeedback;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const setActivePageRef = useRef(setActivePage);
  setActivePageRef.current = setActivePage;

  useEffect(() => {
    return () => {
      for (const timer of openingTimersRef.current.values()) window.clearTimeout(timer);
      openingTimersRef.current.clear();
    };
  }, []);

  useEffect(() => {
    setHostActionRequest(null);
    setHistoryReloadToken(0);
    for (const timer of openingTimersRef.current.values()) window.clearTimeout(timer);
    openingTimersRef.current.clear();
    // Bail out when nothing is pending: the effect must never feed a render
    // loop when the caller passes an inline (unstable-identity) port.
    setOpeningEntryIds((prev) => (prev.size === 0 ? prev : new Set<string>()));
    openRequestTokenRef.current += 1;
    pendingOpenRef.current = null;
    if (!sessionId || !workspacePlayback) return;

    const reqSessionId = sessionId;
    const unsubscribe = workspacePlayback.subscribeFeedback(
      reqSessionId,
      (event: WorkspaceFeedbackEvent) => {
        if (activeSessionIdRef.current !== reqSessionId || event.expectedSessionId !== reqSessionId) {
          return;
        }
        if (event.kind === "player_window_opened") {
          // M8-R98b-2: the host revealed this open's player window, or the
          // open failed/timed out; the clicked row's spinner goes away.
          if (event.entryId) clearOpeningEntry(event.entryId);
          return;
        }
        if (event.kind === "host_action_requested") {
          const rawAction = event.action;
          const action = rawAction ? mapIpcHostActionToUi(rawAction) : null;
          const entryId = event.entryId;
          if (!action || !entryId) {
            publishRef.current(zhCN.viewer.hostEntryMissingNotice, "alert");
            return;
          }
          if (action === "openDefaultApp") {
            void workspacePlayback
              .openDefaultApp({ entryId, expectedSessionId: reqSessionId })
              .catch((err: unknown) => {
                if (activeSessionIdRef.current !== reqSessionId) return;
                const code = (err as { code?: string })?.code;
                if (code === "session_changed") {
                  onSessionChangedRef.current(err as DrivePortError, reqSessionId);
                  return;
                }
                publishRef.current(zhCN.viewer.openDefaultAppFailedNotice, "alert");
              });
            return;
          }
          if (!drivePortRef.current.getEntry) {
            publishRef.current(zhCN.viewer.hostEntryMissingNotice, "alert");
            return;
          }
          void drivePortRef.current
            .getEntry({ entryId, expectedSessionId: reqSessionId })
            .then(
              (detail) => {
                if (activeSessionIdRef.current !== reqSessionId) return;
                const entry = mapDetailToDriveEntry(detail);
                if (action === "share") {
                  onShareRef.current([entry], null);
                  return;
                }
                if (action === "download") {
                  onDownloadRef.current([entry], null);
                  return;
                }
                if (action === "star" && drivePortRef.current.setStarred) {
                  const nextStarred = !entry.starred;
                  void drivePortRef.current
                    .setStarred({
                      entryIds: [entry.id],
                      starred: nextStarred,
                      expectedSessionId: reqSessionId,
                      requestId: crypto.randomUUID(),
                    })
                    .then(
                      () => {
                        if (activeSessionIdRef.current !== reqSessionId) return;
                        publishRef.current(zhCN.viewer.starredUpdated(nextStarred), "check");
                        onContentChanged?.();
                      },
                      (err: unknown) => {
                        if (activeSessionIdRef.current !== reqSessionId) return;
                        const code = (err as { code?: string })?.code;
                        if (code === "session_changed") {
                          onSessionChangedRef.current(err as DrivePortError, reqSessionId);
                          return;
                        }
                        publishRef.current(zhCN.viewer.hostActionResultFailed, "alert");
                      },
                    );
                  return;
                }
                if (action === "keepLongEdge") return;
                setActivePageRef.current("files");
                setHostActionRequest({ token: ++tokenRef.current, action, entry });
              },
              (err: unknown) => {
                if (activeSessionIdRef.current !== reqSessionId) return;
                const code = (err as { code?: string })?.code;
                if (code === "session_changed") {
                  onSessionChangedRef.current(
                    err as DrivePortError,
                    reqSessionId,
                  );
                  return;
                }
                publishRef.current(zhCN.viewer.hostEntryMissingNotice, "alert");
              },
            );
          return;
        }
        if (event.kind === "host_action_result") {
          const ok = event.outcomeCode === "ok" || event.outcomeCode === "succeeded";
          publishRef.current(
            ok ? zhCN.viewer.hostActionResultOk : zhCN.viewer.hostActionResultFailed,
            ok ? "check" : "alert",
          );
          return;
        }
        if (event.kind === "default_app_opened") {
          publishRef.current(zhCN.viewer.defaultAppOpenedNotice, "check");
        }
      },
      (err: unknown) => {
        if (activeSessionIdRef.current !== reqSessionId) return;
        const code = (err as { code?: string })?.code;
        if (code === "session_changed") {
          onSessionChangedRef.current(err as DrivePortError, reqSessionId);
          return;
        }
        publishRef.current(zhCN.viewer.workspaceFeedbackFailedNotice, "alert");
      },
    );

    return () => {
      unsubscribe();
    };
  }, [sessionId, workspacePlayback, activeSessionIdRef]);

  const openMediaEntry = useCallback(
    (entryId: string, fromHistory = false, category?: string): Promise<void> => {
      const clickAt = performance.now();
      if (!workspacePlayback || !sessionId) return Promise.resolve();
      const reqSessionId = sessionId;
      const pending = pendingOpenRef.current;
      if (pending?.entryId === entryId && pending.sessionId === reqSessionId) {
        return pending.promise;
      }
      // M8-R98b-2: from the click until the host reports this open's window
      // revealed/failed/timed out, the clicked row shows the spinner.
      if (isPlayerMediaCategory(category)) markOpeningEntry(entryId);
      const requestToken = ++openRequestTokenRef.current;
      const promise = Promise.resolve().then(async () => {
        // Coalesce clicks dispatched in one UI turn; the desktop fence covers
        // an older request that already started before a newer click arrived.
        if (openRequestTokenRef.current !== requestToken) {
          clearOpeningEntry(entryId);
          return;
        }
        sendPlaybackTimelineMark("click", clickAt);
        try {
          await workspacePlayback.openMedia({ entryId, expectedSessionId: reqSessionId });
        } catch (err) {
          // The failed/timed-out open is a terminal outcome for the spinner.
          clearOpeningEntry(entryId);
          if (openRequestTokenRef.current !== requestToken) return;
          if (activeSessionIdRef.current !== reqSessionId) return;
          const code = (err as { code?: string })?.code;
          if (code === "session_changed") {
            onSessionChangedRef.current(err as DrivePortError, reqSessionId);
            return;
          }
          if (code === "media_unavailable") {
            publishRef.current(zhCN.viewer.mediaUnavailableNotice, "alert");
            if (fromHistory) {
              setHistoryReloadToken((n) => n + 1);
            }
            return;
          }
          if (code === "window_failed") {
            publishRef.current(zhCN.viewer.windowFailedNotice, "alert");
            return;
          }
          if (code === "too_many_viewers") {
            publishRef.current(zhCN.viewer.tooManyViewersNotice, "alert");
            return;
          }
          if (code === "playback_open_timeout") {
            publishRef.current(zhCN.viewer.openTimeoutNotice, "alert");
            return;
          }
          publishRef.current(zhCN.viewer.openMediaFailedNotice, "alert");
        }
      }).finally(() => {
        if (pendingOpenRef.current?.token === requestToken) {
          pendingOpenRef.current = null;
        }
      });
      pendingOpenRef.current = { entryId, sessionId: reqSessionId, token: requestToken, promise };
      return promise;
    },
    [workspacePlayback, sessionId, activeSessionIdRef, markOpeningEntry, clearOpeningEntry],
  );

  const consumeHostActionRequest = useCallback(() => {
    setHostActionRequest(null);
  }, []);

  return {
    hostActionRequest,
    historyReloadToken,
    openMediaEntry,
    consumeHostActionRequest,
    openingEntryIds,
  };
}
