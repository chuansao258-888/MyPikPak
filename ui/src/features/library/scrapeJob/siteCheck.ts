import { useEffect, useSyncExternalStore } from "react";
import type { LibraryPort } from "../../../domain/library";

export type SiteCheckState = "idle" | "open" | "notPassed";

export interface SiteCheckSession {
  expectedSessionId: string;
  waiting?: () => string[];
}

export type SiteCheckRetry = (folderIds: string[]) => void | Promise<void>;

interface Snapshot {
  state: SiteCheckState;
  sessionId: string | null;
}

let snapshot: Snapshot = { state: "idle", sessionId: null };
let active: { sessionId: string; token: number } | null = null;
let revision = 0;
const listeners = new Set<() => void>();

function publish(next: Snapshot) {
  snapshot = next;
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function stateFor(sessionId: string | undefined): SiteCheckState {
  return sessionId && snapshot.sessionId === sessionId ? snapshot.state : "idle";
}

function release(sessionId: string) {
  if (active?.sessionId === sessionId) {
    revision += 1;
    active = null;
  }
  if (snapshot.sessionId === sessionId) publish({ state: "idle", sessionId });
}

export async function open(
  port: Pick<LibraryPort, "siteOpen">,
  session: SiteCheckSession | string,
  retry: SiteCheckRetry,
) {
  const sessionId = typeof session === "string" ? session : session.expectedSessionId;
  if (active?.sessionId === sessionId) return;

  const token = ++revision;
  active = { sessionId, token };
  publish({ state: "open", sessionId });

  let answer: { passed: boolean };
  try {
    answer = await port.siteOpen({ expectedSessionId: sessionId });
  } catch {
    if (active?.token !== token) return;
    active = null;
    publish({ state: "notPassed", sessionId });
    return;
  }
  if (active?.token !== token) return;
  active = null;
  if (!answer.passed) {
    publish({ state: "notPassed", sessionId });
    return;
  }

  publish({ state: "idle", sessionId });
  const folderIds = typeof session === "string" ? [] : session.waiting?.() ?? [];
  try {
    await retry(folderIds);
  } catch {
    // retryPreview owns its failure message; the site check itself has passed.
  }
}

export function useSiteCheckState(sessionId: string | undefined): SiteCheckState {
  const state = useSyncExternalStore(subscribe, () => stateFor(sessionId), () => "idle" as SiteCheckState);
  useEffect(() => {
    if (!sessionId) return;
    if (snapshot.sessionId && snapshot.sessionId !== sessionId) release(snapshot.sessionId);
    return () => release(sessionId);
  }, [sessionId]);
  return state;
}

export function resetSiteCheck() {
  revision += 1;
  active = null;
  publish({ state: "idle", sessionId: null });
}
