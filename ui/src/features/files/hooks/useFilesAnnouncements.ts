import { useCallback, useRef, useState } from "react";
import { useFeedback } from "../../../components/feedback";

interface UseFilesAnnouncementsOptions {
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
}

function useOptionalFeedback() {
  try {
    return useFeedback();
  } catch {
    return null;
  }
}

export function useFilesAnnouncements({ onPublishFeedback }: UseFilesAnnouncementsOptions) {
  const feedback = useOptionalFeedback();
  const [announcement, setAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const announceSeq = useRef(0);

  // STI-14: keyed payload so identical consecutive messages still re-announce.
  const announce = useCallback((text: string) => {
    if (feedback) {
      feedback.announce(text);
      return;
    }
    setAnnouncement({ key: ++announceSeq.current, text });
  }, [feedback]);

  const showToast = useCallback(
    (message: string, icon: "check" | "alert" = "check", action?: { label: string; onClick: () => void }) => {
      if (icon === "alert") {
        if (feedback) feedback.publish({ kind: "error", tone: "error", message });
        else onPublishFeedback?.(message, icon, action);
        return;
      }
      if (onPublishFeedback) onPublishFeedback(message, icon, action);
      else if (feedback) feedback.publish({ kind: "success", tone: "success", message, action });
    },
    [feedback, onPublishFeedback],
  );

  const showError = useCallback(
    (message: string) => {
      if (feedback) {
        feedback.publish({ kind: "error", tone: "error", message });
        return;
      }
      onPublishFeedback?.(message, "alert", undefined);
    },
    [feedback, onPublishFeedback],
  );

  return { announcement, announce, showToast, showError };
}
