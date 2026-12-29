import { useCallback, useRef } from "react";
import { useActiveSessionIdRef } from "./ActiveSessionContext";
import {
  useOptionalFeedback,
  type FeedbackAction,
  type FeedbackTone,
} from "./FeedbackProvider";

export type StepAsidePublish = (
  message: string,
  icon?: "check" | "alert",
  action?: FeedbackAction,
) => number | void;

export type StepAsideWithdraw = (key: number) => void;

export interface StepAsideAttentionInput {
  replaceKey: string;
  message: string;
  kind?: "error" | "partial" | "state";
  tone?: FeedbackTone;
  action?: FeedbackAction;
  startKey?: number;
}

export interface UseStepAsideNoticeOptions {
  publishFeedback?: StepAsidePublish;
  /** Late successes wait here until a notice with 「撤销」 is gone. */
  publishWhenFree?: StepAsidePublish;
  withdrawFeedback?: StepAsideWithdraw;
  sessionId?: string;
}

export interface StepAsideNotice {
  start: (message: string, icon?: "check" | "alert") => number | undefined;
  withdraw: (key: number | undefined) => void;
  succeed: (message: string, startKey?: number, action?: FeedbackAction, icon?: "check" | "alert") => void;
  attention: (input: StepAsideAttentionInput) => number | undefined;
  dismiss: (id: number | undefined) => void;
  isCurrentSession: (expectedSessionId: string) => boolean;
}

/**
 * Shared notice lifecycle for LC-125 step-aside surfaces:
 * shows a short start toast, withdraws it when the action stops or fails,
 * and publishes a lasting app-region notice with an optional action (e.g. 查看).
 */
export function useStepAsideNotice({
  publishFeedback,
  publishWhenFree,
  withdrawFeedback,
  sessionId,
}: UseStepAsideNoticeOptions = {}): StepAsideNotice {
  const feedback = useOptionalFeedback();
  const activeSessionIdRef = useActiveSessionIdRef();
  const fallbackSessionIdRef = useRef<string | undefined>(sessionId);
  if (sessionId !== undefined) fallbackSessionIdRef.current = sessionId;
  const activeSessionRefHolder = useRef(activeSessionIdRef);
  activeSessionRefHolder.current = activeSessionIdRef;
  const publishRef = useRef(publishFeedback);
  publishRef.current = publishFeedback;
  const whenFreeRef = useRef(publishWhenFree);
  whenFreeRef.current = publishWhenFree;
  const withdrawRef = useRef(withdrawFeedback);
  withdrawRef.current = withdrawFeedback;
  const feedbackRef = useRef(feedback);
  feedbackRef.current = feedback;

  const isCurrentSession = useCallback((expectedSessionId: string): boolean => {
    const liveRef = activeSessionRefHolder.current;
    if (liveRef) return liveRef.current === expectedSessionId;
    if (fallbackSessionIdRef.current !== undefined) {
      return fallbackSessionIdRef.current === expectedSessionId;
    }
    return true;
  }, []);

  const start = useCallback((message: string, icon: "check" | "alert" = "check"): number | undefined => {
    const key = publishRef.current?.(message, icon);
    return typeof key === "number" ? key : undefined;
  }, []);

  const withdraw = useCallback((key: number | undefined) => {
    if (key === undefined) return;
    withdrawRef.current?.(key);
  }, []);

  const succeed = useCallback((
    message: string,
    startKey?: number,
    action?: FeedbackAction,
    icon: "check" | "alert" = "check",
  ) => {
    if (startKey !== undefined) {
      withdrawRef.current?.(startKey);
    }
    (whenFreeRef.current ?? publishRef.current)?.(message, icon, action);
  }, []);

  const attention = useCallback((input: StepAsideAttentionInput): number | undefined => {
    if (input.startKey !== undefined) {
      withdrawRef.current?.(input.startKey);
    }
    const store = feedbackRef.current;
    if (store) {
      return store.publish({
        kind: input.kind ?? "error",
        tone: input.tone,
        message: input.message,
        region: "app",
        replaceKey: input.replaceKey,
        action: input.action,
      });
    }
    const key = publishRef.current?.(input.message, "alert", input.action);
    return typeof key === "number" ? key : undefined;
  }, []);

  const dismiss = useCallback((id: number | undefined) => {
    if (id === undefined) return;
    feedbackRef.current?.dismiss(id);
  }, []);

  return { start, withdraw, succeed, attention, dismiss, isCurrentSession };
}
