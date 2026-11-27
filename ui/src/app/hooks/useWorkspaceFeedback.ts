import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import type { IconName } from "../../components";
import type { DriveEntry, DrivePort, DrivePortError } from "../../features/files";
import type { ViewerHostAction } from "../../features/viewer";
import {
  mapIpcHostActionToUi,
  type WorkspaceFeedbackEvent,
  type WorkspacePlaybackPort,
} from "../../ipc/playbackAdapter";
import { zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

export interface HostActionRequest {
  token: number;
  action: ViewerHostAction;
  entry: DriveEntry;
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
}: UseWorkspaceFeedbackOptions) {
  const [hostActionRequest, setHostActionRequest] = useState<HostActionRequest | null>(null);
  const [historyReloadToken, setHistoryReloadToken] = useState(0);
  const tokenRef = useRef(0);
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
    setHostActionRequest(null);
    setHistoryReloadToken(0);
    if (!sessionId || !workspacePlayback) return;

    const reqSessionId = sessionId;
    const unsubscribe = workspacePlayback.subscribeFeedback(
      reqSessionId,
      (event: WorkspaceFeedbackEvent) => {
        if (activeSessionIdRef.current !== reqSessionId || event.expectedSessionId !== reqSessionId) {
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
    async (entryId: string, fromHistory = false) => {
      if (!workspacePlayback || !sessionId) return;
      const reqSessionId = sessionId;
      try {
        await workspacePlayback.openMedia({ entryId, expectedSessionId: reqSessionId });
      } catch (err) {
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
        publishRef.current(zhCN.viewer.openMediaFailedNotice, "alert");
      }
    },
    [workspacePlayback, sessionId, activeSessionIdRef],
  );

  const consumeHostActionRequest = useCallback(() => {
    setHostActionRequest(null);
  }, []);

  return {
    hostActionRequest,
    historyReloadToken,
    openMediaEntry,
    consumeHostActionRequest,
  };
}
