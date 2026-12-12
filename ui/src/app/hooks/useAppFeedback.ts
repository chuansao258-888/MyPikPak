import { useCallback, useRef, useState } from "react";
import type { IconName } from "../../components";

export interface AppToastState {
  /** Bumped when the same toast is published again: restarts its countdown without remounting. */
  renewal?: number;
  key: number;
  message: string;
  icon: IconName;
  action?: { label: string; onClick: () => void };
  onDone?: () => void;
}

interface UseAppFeedbackOptions {
  onBeforePublish?: () => void;
}

export function useAppFeedback({ onBeforePublish }: UseAppFeedbackOptions = {}) {
  const [appAnnouncement, setAppAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const [appToast, setAppToast] = useState<AppToastState | null>(null);
  const appToastRef = useRef<AppToastState | null>(null);
  appToastRef.current = appToast;
  const appToastSeq = useRef(0);
  const appAnnounceSeq = useRef(0);
  const onBeforePublishRef = useRef(onBeforePublish);
  onBeforePublishRef.current = onBeforePublish;

  const announceApp = useCallback((text: string) => {
    setAppAnnouncement({ key: ++appAnnounceSeq.current, text });
  }, []);

  const publishFeedback = useCallback((
    message: string,
    icon: IconName = "check",
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => {
    onBeforePublishRef.current?.();
    // The same toast already on screen stays mounted (no re-entrance flash); only its action refreshes.
    setAppToast((current) => current && current.message === message && current.icon === icon
      ? { ...current, action, onDone, renewal: (current.renewal ?? 0) + 1 }
      : { key: ++appToastSeq.current, message, icon, action, onDone });
  }, []);

  const clearAppToast = useCallback(() => {
    setAppToast(null);
  }, []);

  const dismissAppToast = useCallback(() => {
    appToastRef.current?.onDone?.();
    setAppToast(null);
  }, []);

  return {
    appAnnouncement,
    appToast,
    announceApp,
    publishFeedback,
    clearAppToast,
    dismissAppToast,
  };
}
