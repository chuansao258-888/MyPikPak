import { useCallback, useRef, useState } from "react";

interface UseFilesAnnouncementsOptions {
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
}

export function useFilesAnnouncements({ onPublishFeedback }: UseFilesAnnouncementsOptions) {
  const [announcement, setAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const announceSeq = useRef(0);

  // STI-14: keyed payload so identical consecutive messages still re-announce.
  const announce = useCallback((text: string) => {
    setAnnouncement({ key: ++announceSeq.current, text });
  }, []);

  const showToast = useCallback(
    (message: string, icon: "check" | "alert" = "check", action?: { label: string; onClick: () => void }) => {
      onPublishFeedback?.(message, icon, action);
    },
    [onPublishFeedback],
  );

  return { announcement, announce, showToast };
}
