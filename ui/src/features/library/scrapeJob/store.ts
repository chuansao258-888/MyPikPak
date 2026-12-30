import { createContext, useContext, useState, useSyncExternalStore } from "react";
import type { LibraryWork } from "../../../domain/library";
import type { ScrapeJobActions, ScrapeJobState } from "./useScrapeJob";

export type ScrapeChip = "all" | "writable" | "choose" | "unmatched" | "written";

/** D2: what 影库 lends to the job while it is mounted. */
export interface LibraryBinding {
  reload: () => Promise<void>;
  works: readonly LibraryWork[];
  /** LC-96 R3: re-read the files of the open work after its subtitle job ends. */
  refreshWork?: (folderId: string) => void;
}

const NO_LIBRARY: LibraryBinding = { reload: async () => undefined, works: [] };
const nothing = () => undefined;
const nothingYet = async () => undefined;

const IDLE_STATE: ScrapeJobState = {
  ready: false, sessionId: null, libraryPort: undefined, jobId: null, open: false, single: null, rows: [], names: new Map(),
  busy: false, retrying: null, loadingList: false, error: "", overwrite: false, withSubtitles: true, autoWrite: false,
  eligible: () => false, writable: [], writes: new Map(), unfinished: [], subtitleStates: {},
  lookup: { visible: false, running: false, total: 0, done: 0, matched: 0, waiting: 0, failed: 0, remaining: 0, dropCount: 0 },
  writeProgress: { running: false, done: 0, total: 0 },
  progressRows: [], progressHidden: 0, siteCheck: "idle", siteCheckNeeded: false,
};

const IDLE_ACTIONS: ScrapeJobActions = {
  startPreview: nothingYet, retryPreview: nothingYet, chooseCandidate: nothingYet, closePanel: nothing, loadResults: nothingYet, openResults: nothingYet,
  stopPreview: async () => true, commitWorks: nothingYet,
  stopWriting: nothing, leaveOut: nothing, restore: nothing, retryOp: nothingYet, discardOp: nothingYet, retryAllOps: nothingYet,
  discardAllOps: nothingYet, refreshOps: nothingYet, findSubtitle: nothingYet, refreshSubtitleStatus: nothingYet,
  check: nothing, setOverwrite: nothing, setWithSubtitles: nothing, setAutoWrite: nothing, learnNames: nothing, nameVisible: nothing, openSiteCheck: nothing,
};

/** D1: one value per session. `actions` is one object for the life of the store; its functions call the newest closure. */
export function createScrapeJobStore() {
  let state = IDLE_STATE;
  let current = IDLE_ACTIONS;
  const listeners = new Set<() => void>();
  const library = { current: NO_LIBRARY };
  const set = (next: ScrapeJobState) => {
    if (next === state) return;
    state = next;
    for (const listener of [...listeners]) listener();
  };
  const actions = Object.fromEntries((Object.keys(IDLE_ACTIONS) as (keyof ScrapeJobActions)[]).map((name) =>
    [name, (...args: unknown[]) => (current[name] as (...values: unknown[]) => unknown)(...args)],
  )) as unknown as ScrapeJobActions;
  return {
    actions,
    library,
    getState: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    publish(next: ScrapeJobState, newest: ScrapeJobActions) {
      current = newest;
      set(next);
    },
    reset() {
      current = IDLE_ACTIONS;
      set(IDLE_STATE);
    },
    bindLibrary(binding: LibraryBinding) {
      library.current = binding;
      actions.learnNames();
      return () => { if (library.current === binding) library.current = NO_LIBRARY; };
    },
  };
}
export type ScrapeJobStore = ReturnType<typeof createScrapeJobStore>;

export const ScrapeJobContext = createContext<ScrapeJobStore>(createScrapeJobStore());

export function useScrapeJobStore(): ScrapeJobStore {
  return useState(createScrapeJobStore)[0];
}

/** Renders again only when the selected value is another one, so a selector returns a value or a part of the state. */
export function useScrapeJobState<T>(selector: (state: ScrapeJobState) => T): T {
  const store = useContext(ScrapeJobContext);
  return useSyncExternalStore(store.subscribe, () => selector(store.getState()));
}

export function useScrapeJobActions(): ScrapeJobActions {
  return useContext(ScrapeJobContext).actions;
}
