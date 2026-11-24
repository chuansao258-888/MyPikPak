import { useCallback, useRef, useState } from "react";
import type { IconName } from "../../../components";
import type { ArchivePortError } from "../state/types";

export function useArchiveFeedback({ sessionId, onPublishFeedback, onSessionChanged }: {
  sessionId: string;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
  onSessionChanged: (error: ArchivePortError, expectedSessionId: string) => void;
}) {
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const [toast, setToast] = useState<{ id: number; message: string; icon: IconName } | null>(null);
  const toastSeq = useRef(0);
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const showToast = (message: string, icon: IconName = "check") => {
    if (onPublishFeedback) onPublishFeedback(message, icon);
    else {
      toastSeq.current += 1;
      setToast({ id: toastSeq.current, message, icon });
    }
  };

  const handleFailure = useCallback((raw: unknown): ArchivePortError => {
    const failure = raw as ArchivePortError;
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  return { notice, setNotice, toast, setToast, showToast, handleFailure };
}
