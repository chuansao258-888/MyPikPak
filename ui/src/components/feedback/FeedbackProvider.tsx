import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { FeedbackToastHost } from "../Toast";
import "./feedback.css";

export type FeedbackKind = "success" | "partial" | "state" | "error";
export type FeedbackTone = "info" | "success" | "warning" | "error";

export interface FeedbackAction {
  label: string;
  onClick: () => void;
}

/** R17 / UIF-04: the single feedback entry point input. */
export interface FeedbackPublishInput {
  kind: FeedbackKind;
  tone?: FeedbackTone;
  message: string;
  action?: FeedbackAction;
  onDone?: () => void;
  region?: string;
  replaceKey?: string;
}

export interface FeedbackTransientState {
  key: number;
  message: string;
  tone: FeedbackTone;
  action?: FeedbackAction;
  onDone?: () => void;
  renewal?: number;
  replaceKey?: string;
}

export interface FeedbackInlineItem {
  id: number;
  kind: "partial" | "state" | "error";
  tone: FeedbackTone;
  message: string;
  action?: FeedbackAction;
  onDone?: () => void;
  region: string;
  replaceKey?: string;
}

export interface FeedbackActions {
  publish: (input: FeedbackPublishInput) => number;
  announce: (text: string) => void;
  dismissTransient: (key?: number) => void;
  clearTransient: (key?: number) => void;
  dismiss: (id: number) => void;
  clearRegion: (region: string) => void;
}

export interface FeedbackState {
  inlineItems: readonly FeedbackInlineItem[];
  transient: FeedbackTransientState | null;
  /** FB-21: accessible label of the T3 close button, supplied by the app shell (components never import locales). */
  dismissLabel?: string;
}

export interface FeedbackProviderProps {
  children: ReactNode;
  defaultRegion?: string;
  onBeforePublish?: () => void;
  dismissLabel?: string;
}

const DEFAULT_REGION = "app";

const FeedbackActionsContext = createContext<FeedbackActions | null>(null);
const FeedbackStateContext = createContext<FeedbackState>({ inlineItems: [], transient: null });

function defaultTone(kind: FeedbackKind): FeedbackTone {
  switch (kind) {
    case "success":
      return "success";
    case "partial":
      return "warning";
    case "error":
      return "error";
    default:
      return "info";
  }
}

// reuse-ignore: UIF R17 entry point (UIF-04); InlineNotice stays as its rendering primitive
export function FeedbackProvider({ children, defaultRegion = DEFAULT_REGION, onBeforePublish, dismissLabel }: FeedbackProviderProps) {
  const [inlineItems, setInlineItems] = useState<FeedbackInlineItem[]>([]);
  const [transient, setTransient] = useState<FeedbackTransientState | null>(null);
  const [announcement, setAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const inlineRef = useRef<FeedbackInlineItem[]>([]);
  const transientRef = useRef<FeedbackTransientState | null>(null);
  const seq = useRef(0);
  const announceSeq = useRef(0);
  const onBeforePublishRef = useRef(onBeforePublish);
  onBeforePublishRef.current = onBeforePublish;
  const defaultRegionRef = useRef(defaultRegion);
  defaultRegionRef.current = defaultRegion;

  const updateInline = useCallback((next: FeedbackInlineItem[]) => {
    inlineRef.current = next;
    setInlineItems(next);
  }, []);

  const clearTransient = useCallback((key?: number) => {
    if (key !== undefined && transientRef.current?.key !== key) return;
    transientRef.current = null;
    setTransient(null);
  }, []);

  const dismissTransient = useCallback((key?: number) => {
    const current = transientRef.current;
    if (!current || (key !== undefined && current.key !== key)) return;
    transientRef.current = null;
    setTransient(null);
    current.onDone?.();
  }, []);

  const publish = useCallback((input: FeedbackPublishInput): number => {
    const tone = input.tone ?? defaultTone(input.kind);
    const isError = input.kind === "error" || tone === "error";
    if (input.kind === "success" && !isError) {
      onBeforePublishRef.current?.();
      const current = transientRef.current;
      if (current && current.message === input.message && current.tone === tone
        && current.replaceKey === input.replaceKey) {
        const renewed: FeedbackTransientState = {
          ...current,
          action: input.action,
          onDone: input.onDone,
          renewal: (current.renewal ?? 0) + 1,
        };
        transientRef.current = renewed;
        setTransient(renewed);
        return current.key;
      }
      current?.onDone?.();
      const key = ++seq.current;
      const item: FeedbackTransientState = {
        key,
        message: input.message,
        tone,
        action: input.action,
        onDone: input.onDone,
        replaceKey: input.replaceKey,
        renewal: 0,
      };
      transientRef.current = item;
      setTransient(item);
      return key;
    }

    const region = input.region ?? defaultRegionRef.current;
    const kind: FeedbackInlineItem["kind"] = isError ? "error" : input.kind === "partial" ? "partial" : "state";
    const current = inlineRef.current;
    if (input.replaceKey !== undefined) {
      const index = current.findIndex((existing) => existing.region === region && existing.replaceKey === input.replaceKey);
      if (index >= 0) {
        const previous = current[index]!;
        const replacement: FeedbackInlineItem = {
          id: previous.id,
          kind,
          tone,
          message: input.message,
          action: input.action,
          onDone: input.onDone,
          region,
          replaceKey: input.replaceKey,
        };
        const next = current.slice();
        next[index] = replacement;
        updateInline(next);
        previous.onDone?.();
        return replacement.id;
      }
    }
    const id = ++seq.current;
    const item: FeedbackInlineItem = {
      id,
      kind,
      tone,
      message: input.message,
      action: input.action,
      onDone: input.onDone,
      region,
      replaceKey: input.replaceKey,
    };
    updateInline([...current, item]);
    return id;
  }, [updateInline]);

  const dismiss = useCallback((id: number) => {
    const currentTransient = transientRef.current;
    if (currentTransient?.key === id) {
      transientRef.current = null;
      setTransient(null);
      currentTransient.onDone?.();
      return;
    }
    const current = inlineRef.current;
    const item = current.find((existing) => existing.id === id);
    if (!item) return;
    updateInline(current.filter((existing) => existing.id !== id));
    item.onDone?.();
  }, [updateInline]);

  const clearRegion = useCallback((region: string) => {
    const current = inlineRef.current;
    const removed = current.filter((item) => item.region === region);
    if (removed.length === 0) return;
    updateInline(current.filter((item) => item.region !== region));
    for (const item of removed) item.onDone?.();
  }, [updateInline]);

  const announce = useCallback((text: string) => {
    setAnnouncement({ key: ++announceSeq.current, text });
  }, []);

  const actions = useMemo<FeedbackActions>(() => ({
    publish,
    announce,
    dismissTransient,
    clearTransient,
    dismiss,
    clearRegion,
  }), [publish, announce, dismissTransient, clearTransient, dismiss, clearRegion]);

  const state = useMemo<FeedbackState>(() => ({ inlineItems, transient, dismissLabel }), [inlineItems, transient, dismissLabel]);

  return (
    <FeedbackActionsContext.Provider value={actions}>
      <FeedbackStateContext.Provider value={state}>
        {children}
        <FeedbackToastHost item={transient} onDone={() => dismissTransient(transient?.key)} />
        <div className="mp-sr-only" aria-live="polite">
          {announcement ? <span key={announcement.key}>{announcement.text}</span> : null}
        </div>
      </FeedbackStateContext.Provider>
    </FeedbackActionsContext.Provider>
  );
}

export function useFeedback(): FeedbackActions {
  const context = useContext(FeedbackActionsContext);
  if (!context) {
    throw new Error("useFeedback must be used inside FeedbackProvider");
  }
  return context;
}

/** Feedback actions when a FeedbackProvider is mounted, else null (isolated renders fall back to the caller's publisher). */
export function useOptionalFeedback(): FeedbackActions | null {
  return useContext(FeedbackActionsContext);
}

export function useFeedbackState(): FeedbackState {
  return useContext(FeedbackStateContext);
}
