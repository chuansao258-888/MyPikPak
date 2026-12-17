import { useCallback, useRef, useState } from "react";
import type { IconName } from "../../../components";
import type { ArchivePortError } from "../state/types";
import { useOptionalFeedback } from "./useOptionalFeedback";

export function useArchiveFeedback({ sessionId, onPublishFeedback, onSessionChanged }: {
  sessionId: string;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
  onSessionChanged: (error: ArchivePortError, expectedSessionId: string) => void;
}) {
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const feedback = useOptionalFeedback();
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const showToast = (message: string, icon: IconName = "check") => {
    if (onPublishFeedback) onPublishFeedback(message, icon);
    else if (feedback) {
      if (icon === "alert") feedback.publish({ kind: "error", tone: "error", message, region: "archive", replaceKey: "archive-page" });
      else feedback.publish({ kind: "success", tone: icon === "check" ? "success" : "info", message });
    }
  };

  const handleFailure = useCallback((raw: unknown): ArchivePortError => {
    const failure = raw as ArchivePortError;
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  return { notice, setNotice, showToast, handleFailure };
}
