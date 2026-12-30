import { Component, useLayoutEffect, useState, type ReactNode } from "react";
import type { LibraryPort } from "../../../domain/library";
import { PREFS_KEY_PREFIX } from "../domain/snapshot";
import type { ScrapeChip, ScrapeJobStore } from "./store";
import { useScrapeJob } from "./useScrapeJob";

interface Props {
  store: ScrapeJobStore;
  libraryPort: LibraryPort;
  sessionId: string;
  accountKey: string;
  folderName?: (folderId: string) => Promise<string>;
  /** D5: goes to the page that lists the look-up. */
  openResults?: (chip?: ScrapeChip) => void;
  notice?: { publish: (message: string, icon: "check" | "alert", action?: { label: string; onClick: () => void }) => void; pageShown: boolean };
}

function readStoredFlag(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === null) return fallback;
    return raw !== "0";
  } catch {
    return fallback;
  }
}

function writeStoredFlag(key: string, next: boolean) {
  try { localStorage.setItem(key, next ? "1" : "0"); } catch { /* storage may be unavailable */ }
}

/** SCRX R13 / LC-146 R1: subtitles default on, automatic write defaults off; both remembered per account. */
export function useScrapeSubtitles(accountKey: string) {
  const subtitlesKey = `${PREFS_KEY_PREFIX}${accountKey}:scrape-subtitles`;
  const autoKey = `${PREFS_KEY_PREFIX}${accountKey}:scrape-auto-write`;
  const [checked, set] = useState<boolean>(() => readStoredFlag(subtitlesKey, true));
  const [autoWrite, setAuto] = useState<boolean>(() => readStoredFlag(autoKey, false));
  /** Only a choice of the user is stored: the host runs from the start of the app. */
  const choose = (next: boolean) => {
    set(next);
    writeStoredFlag(subtitlesKey, next);
  };
  const chooseAuto = (next: boolean) => {
    setAuto(next);
    writeStoredFlag(autoKey, next);
  };
  return { checked, set: choose, autoWrite, setAutoWrite: chooseAuto };
}

function whenIdle(run: () => void) {
  const w = window as Window & { requestIdleCallback?: (callback: () => void, options?: { timeout: number }) => number; cancelIdleCallback?: (id: number) => void };
  if (w.requestIdleCallback) {
    const id = w.requestIdleCallback(run, { timeout: 2_000 });
    return () => w.cancelIdleCallback?.(id);
  }
  const timer = window.setTimeout(run, 1_200);
  return () => window.clearTimeout(timer);
}

function RunningJob({ store, libraryPort, sessionId, accountKey, folderName, openResults, notice }: Props) {
  const subtitles = useScrapeSubtitles(accountKey);
  const { state, actions } = useScrapeJob({
    port: libraryPort, sessionId, library: store.library, subtitles, firstReads: whenIdle, folderName, showResults: openResults, publishNotice: (message, icon, action) => {
      if (!notice || notice.pageShown || !document.hasFocus()) return;
      if (action) notice.publish(message, icon, action);
      else notice.publish(message, icon);
    },
  });
  // UX-01: published before the paint, so a click shows its result in the same frame.
  useLayoutEffect(() => { store.publish(state, actions); });
  useLayoutEffect(() => () => store.reset(), [store]);
  return null;
}

class JobBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown) {
    const message = error instanceof Error ? error.stack ?? error.message : String(error);
    window.dispatchEvent(new CustomEvent("mypikpak:diag", { detail: { level: "error", source: "library.scrapeJob", message } }));
  }

  render() {
    return this.state.failed ? null : this.props.children;
  }
}

/** D1: runs the look-up and the writes of one session outside of every page. The app mounts it with the session as key. */
export function ScrapeJobHost(props: Props) {
  return <JobBoundary><RunningJob {...props} /></JobBoundary>;
}
