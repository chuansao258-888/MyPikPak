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
  needed: boolean;
}

const IDLE_SNAPSHOT: Snapshot = { state: "idle", sessionId: null, needed: false };
let snapshot: Snapshot = IDLE_SNAPSHOT;
let active: { sessionId: string; token: number } | null = null;
let revision = 0;
let neededRevision = 0;
const listeners = new Set<() => void>();

function publish(next: Snapshot) {
  snapshot = next;
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function snapshotFor(sessionId: string | undefined): Snapshot {
  return sessionId && snapshot.sessionId === sessionId ? snapshot : IDLE_SNAPSHOT;
}

function publishNeeded(sessionId: string, needed: boolean) {
  if (active && active.sessionId !== sessionId) return;
  if (snapshot.sessionId === sessionId) {
    if (snapshot.needed !== needed) publish({ ...snapshot, needed });
    return;
  }
  publish({ state: "idle", sessionId, needed });
}

export async function readNeeded(port: Pick<LibraryPort, "siteState">, sessionId: string) {
  const token = ++neededRevision;
  try {
    const answer = await port.siteState({ expectedSessionId: sessionId });
    if (token === neededRevision) publishNeeded(sessionId, answer.needed);
  } catch {
    // A failed read keeps the last known value for this session.
  }
}

function release(sessionId: string) {
  if (active?.sessionId === sessionId || snapshot.sessionId === sessionId) neededRevision += 1;
  if (active?.sessionId === sessionId) {
    revision += 1;
    active = null;
  }
  if (snapshot.sessionId === sessionId) publish({ state: "idle", sessionId, needed: false });
}

export async function open(
  port: Pick<LibraryPort, "siteOpen"> & Partial<Pick<LibraryPort, "siteState">>,
  session: SiteCheckSession | string,
  retry: SiteCheckRetry,
) {
  const sessionId = typeof session === "string" ? session : session.expectedSessionId;
  if (active?.sessionId === sessionId) return;

  const token = ++revision;
  active = { sessionId, token };
  publish({ ...snapshotFor(sessionId), state: "open", sessionId, needed: snapshotFor(sessionId).needed });

  let answer: { passed: boolean };
  try {
    answer = await port.siteOpen({ expectedSessionId: sessionId });
  } catch {
    if (active?.token !== token) return;
    active = null;
    publish({ ...snapshotFor(sessionId), state: "notPassed", sessionId, needed: snapshotFor(sessionId).needed });
    return;
  }
  if (active?.token !== token) return;
  active = null;
  if (!answer.passed) {
    publish({ ...snapshotFor(sessionId), state: "notPassed", sessionId, needed: snapshotFor(sessionId).needed });
    return;
  }

  publish({ ...snapshotFor(sessionId), state: "idle", sessionId, needed: false });
  if (port.siteState) void readNeeded({ siteState: port.siteState }, sessionId);
  const folderIds = typeof session === "string" ? [] : session.waiting?.() ?? [];
  if (!folderIds.length) return;
  try {
    await retry(folderIds);
  } catch {
    // retryPreview owns its failure message; the site check itself has passed.
  }
}

export function useSiteCheck(sessionId: string | undefined): Pick<Snapshot, "state" | "needed"> {
  const current = useSyncExternalStore(subscribe, () => snapshotFor(sessionId), () => IDLE_SNAPSHOT);
  useEffect(() => {
    if (!sessionId) return;
    if (snapshot.sessionId && snapshot.sessionId !== sessionId) release(snapshot.sessionId);
    return () => release(sessionId);
  }, [sessionId]);
  return current;
}

export function useSiteCheckState(sessionId: string | undefined): SiteCheckState {
  return useSiteCheck(sessionId).state;
}

export function resetSiteCheck() {
  revision += 1;
  neededRevision += 1;
  active = null;
  publish(IDLE_SNAPSHOT);
}
