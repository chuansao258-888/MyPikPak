import { useCallback } from "react";
import { useOptionalFeedback } from "../../components";

export function usePublishError(publishFeedback: (message: string) => void) {
  const feedback = useOptionalFeedback();
  return useCallback((message: string) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
    else publishFeedback(message);
  }, [feedback, publishFeedback]);
}
