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
import { isSessionChangedError } from "../../domain/portError";
import { readSubtitleAiNotice } from "../../ipc/subtitleAiSeam";
import { zhCN } from "../../locales/zh-CN";
import { shares as shareCopy } from "../../locales/zh-CN/shares";
import type { PlaybackOrder } from "../../domain/playback";
import type { AppRoute } from "../routes";

export interface HostActionRequest {
  token: number;
  action: ViewerHostAction;
  entry: DriveEntry;
}

export interface SaveSharedRequest {
  token: number;
  entryId: string;
}

export interface UseWorkspaceFeedbackOptions {
  sessionId: string | undefined;
  activeSessionIdRef: RefObject<string | null>;
  workspacePlayback?: WorkspacePlaybackPort;
  drivePort: DrivePort;
  setActivePage: (page: AppRoute) => void;
  externalShareOpen?: boolean;
  onShare: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onDownload: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  publishFeedback: (message: string, icon?: IconName, action?: { label: string; onClick: () => void }) => void;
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
  externalShareOpen,
  onShare,
  onDownload,
  publishFeedback,
  onSessionChanged,
  onContentChanged,
}: UseWorkspaceFeedbackOptions) {
  const [hostActionRequest, setHostActionRequest] = useState<HostActionRequest | null>(null);
  const [saveSharedRequest, setSaveSharedRequest] = useState<SaveSharedRequest | null>(null);
  const [historyReloadToken, setHistoryReloadToken] = useState(0);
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
  const externalShareOpenRef = useRef(externalShareOpen);
  externalShareOpenRef.current = externalShareOpen;

  useEffect(() => {
    setHostActionRequest(null);
    setSaveSharedRequest(null);
    setHistoryReloadToken(0);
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
        const subtitleAi = readSubtitleAiNotice(event);
        if (subtitleAi) {
          const t = zhCN.viewer;
          if (subtitleAi.kind === "done") {
            publishRef.current(t.subtitleAiDoneNotice, "check");
            return;
          }
          if (subtitleAi.kind === "failed") {
            publishRef.current(t.subtitleAiFailedNotice, "alert");
            return;
          }
          publishRef.current(t.subtitleAiContinuesNotice, "info", workspacePlayback.stopSubtitleRun ? {
            label: t.subtitleAiStop,
            onClick: () => {
              void workspacePlayback.stopSubtitleRun?.({ runId: subtitleAi.runId, expectedSessionId: reqSessionId })
                .catch((err: unknown) => {
                  if (activeSessionIdRef.current !== reqSessionId) return;
                  if (isSessionChangedError(err)) {
                    onSessionChangedRef.current(err as DrivePortError, reqSessionId);
                    return;
                  }
                  publishRef.current(t.subtitleAiStopFailedNotice, "alert");
                });
            },
          } : undefined);
          return;
        }
        if (event.kind === "player_window_opened") {
          // VWR-B23-1: the host still sends this open outcome; the list
          // spinner it used to clear is gone, so nothing is published here.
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
          if (action === "saveShared") {
            if (externalShareOpenRef.current === false) {
              publishRef.current(shareCopy.external.closedForSave, "alert");
              return;
            }
            setActivePageRef.current("external");
            setSaveSharedRequest({ token: ++tokenRef.current, entryId });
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
    (entryId: string, fromHistory = false, _category?: string, order?: PlaybackOrder): Promise<void> => {
      const clickAt = performance.now();
      if (!workspacePlayback || !sessionId) return Promise.resolve();
      const reqSessionId = sessionId;
      const pending = pendingOpenRef.current;
      if (pending?.entryId === entryId && pending.sessionId === reqSessionId) {
        return pending.promise;
      }
      const requestToken = ++openRequestTokenRef.current;
      const promise = Promise.resolve().then(async () => {
        // Coalesce clicks dispatched in one UI turn; the desktop fence covers
        // an older request that already started before a newer click arrived.
        if (openRequestTokenRef.current !== requestToken) return;
        sendPlaybackTimelineMark("click", clickAt);
        try {
          await workspacePlayback.openMedia({
            entryId,
            expectedSessionId: reqSessionId,
            ...(order ? { order } : {}),
          });
        } catch (err) {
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
    [workspacePlayback, sessionId, activeSessionIdRef],
  );

  const consumeHostActionRequest = useCallback(() => {
    setHostActionRequest(null);
  }, []);

  const consumeSaveSharedRequest = useCallback(() => {
    setSaveSharedRequest(null);
  }, []);

  return {
    hostActionRequest,
    saveSharedRequest,
    historyReloadToken,
    openMediaEntry,
    consumeHostActionRequest,
    consumeSaveSharedRequest,
  };
}
