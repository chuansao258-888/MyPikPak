import { useCallback, useRef, type MutableRefObject } from "react";
import { zhCN } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/parse";
import type { DrivePort, FilesState } from "../state/types";

const REFRESH_FAILURE_CODES = new Set(["network_failed", "drive_timeout"]);

interface UseFilesRefreshOptions {
  active: boolean;
  activationEpoch: number;
  sessionId: string;
  drivePort: DrivePort;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  onRetryInitial: () => void;
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
}

export function useFilesRefresh({
  active,
  activationEpoch,
  sessionId,
  drivePort,
  stateRef,
  mountedRef,
  onRetryInitial,
  onPublishFeedback,
}: UseFilesRefreshOptions) {
  const activeRef = useRef(active);
  activeRef.current = active;
  const activationEpochRef = useRef(activationEpoch);
  activationEpochRef.current = activationEpoch;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const onPublishFeedbackRef = useRef(onPublishFeedback);
  onPublishFeedbackRef.current = onPublishFeedback;

  return useCallback(() => {
    const current = stateRef.current;
    const scope = {
      sessionId,
      stateSessionId: current.sessionId,
      parentId: current.parentId,
      facet: current.facet,
      activationEpoch,
    };
    const answer = drivePortRef.current.forceSync?.({ expectedSessionId: sessionId });
    onRetryInitial();
    if (!answer) return;

    void answer.then(undefined, (error: unknown) => {
      if (!mountedRef.current || !activeRef.current || sessionIdRef.current !== scope.sessionId) return;
      const latest = stateRef.current;
      if (
        latest.sessionId !== scope.stateSessionId
        || latest.parentId !== scope.parentId
        || latest.facet !== scope.facet
        || activationEpochRef.current !== scope.activationEpoch
      ) return;
      if (!REFRESH_FAILURE_CODES.has(parseDrivePortError(error).code)) return;
      onPublishFeedbackRef.current?.(zhCN.files.refreshFailed, "alert");
    });
  }, [activationEpoch, mountedRef, onRetryInitial, sessionId, stateRef]);
}
