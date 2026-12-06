import { useCallback, useEffect, useRef, useState } from "react";
import type { IconName } from "../../components";

export interface AppToastState {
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
  const [toastSession, setToastSession] = useState<string | null>(null);
  const [appAnnouncement, setAppAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const [appToast, setAppToast] = useState<AppToastState | null>(null);
  const appToastRef = useRef<AppToastState | null>(null);
  appToastRef.current = appToast;
  const appToastSeq = useRef(0);
  const appAnnounceSeq = useRef(0);
  const toasted = useRef<string | null>(null);
  const onBeforePublishRef = useRef(onBeforePublish);
  onBeforePublishRef.current = onBeforePublish;

  const announceApp = useCallback((text: string) => {
    setAppAnnouncement({ key: ++appAnnounceSeq.current, text });
  }, []);

  const showLoginToast = useCallback((id: string) => {
    if (toasted.current === id) return;
    toasted.current = id;
    setToastSession(id);
  }, []);

  useEffect(() => {
    if (!toastSession) return;
    // OQ-01: the login confirmation stays 4 s (the CSS life animation matches).
    const timer = setTimeout(() => setToastSession(null), 4000);
    return () => clearTimeout(timer);
  }, [toastSession]);

  const publishFeedback = useCallback((
    message: string,
    icon: IconName = "check",
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => {
    onBeforePublishRef.current?.();
    setAppToast({ key: ++appToastSeq.current, message, icon, action, onDone });
  }, []);

  const clearAppToast = useCallback(() => {
    setAppToast(null);
  }, []);

  const dismissAppToast = useCallback(() => {
    appToastRef.current?.onDone?.();
    setAppToast(null);
  }, []);

  return {
    toastSession,
    appAnnouncement,
    appToast,
    announceApp,
    showLoginToast,
    publishFeedback,
    clearAppToast,
    dismissAppToast,
  };
}
