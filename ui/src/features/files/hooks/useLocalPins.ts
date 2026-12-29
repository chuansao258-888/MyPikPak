import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { formatEntryModified, formatEntrySize } from "../format";
import type { DriveEntry, DrivePort, LocalPin } from "../state/types";

function mergeLoadedPins(
  snapshot: { sessionId: string; pins: LocalPin[] },
  sessionId: string,
  loaded: LocalPin[],
  baseline: ReadonlyMap<string, number>,
  versions: ReadonlyMap<string, number>,
) {
  const changed = (id: string) => versions.get(id) !== baseline.get(id);
  return {
    sessionId,
    pins: [
      ...(snapshot.sessionId === sessionId ? snapshot.pins.filter((pin) => changed(pin.entryId)) : []),
      ...loaded.filter((pin) => !changed(pin.entryId)),
    ],
  };
}

export function useLocalPins(
  sessionId: string | undefined,
  drivePort: DrivePort,
  /** CONS-R7 / UX-01: invoked once per operation that rolled back, so the caller can show the page error. */
  onWriteError?: (error: unknown) => void,
) {
  const [snapshot, setSnapshot] = useState<{ sessionId: string; pins: LocalPin[] }>({ sessionId: "", pins: [] });
  const [loadedSession, setLoadedSession] = useState<string | null>(null);
  // CONS-R11: size/modified captured from the drive entry at pin time; the pin snapshot carries none.
  const [knownMeta, setKnownMeta] = useState<ReadonlyMap<string, { sizeLabel: string; modifiedLabel: string }>>(() => new Map());
  const current = useRef(sessionId);
  const versions = useRef(new Map<string, number>());
  const pending = useRef(new Map<string, Promise<void>>());
  const defaults = useRef<{ sessionId: string | undefined; started: boolean; asking: boolean; retry: boolean; pending: boolean }>({ sessionId, started: false, asking: false, retry: false, pending: true });
  if (defaults.current.sessionId !== sessionId) {
    defaults.current = { sessionId, started: false, asking: false, retry: false, pending: true };
  }
  current.current = sessionId;
  const pins = snapshot.sessionId === sessionId ? snapshot.pins : [];
  useEffect(() => {
    if (!sessionId || !drivePort.listPins) {
      setLoadedSession(null);
      return;
    }
    let active = true;
    const initialVersions = new Map(versions.current);
    setLoadedSession(null);
    setSnapshot({ sessionId, pins: [] });
    void drivePort.listPins({ expectedSessionId: sessionId }).then((loaded) => {
      if (!active) return;
      setSnapshot((state) => mergeLoadedPins(state, sessionId, loaded, initialVersions, versions.current));
      setLoadedSession(sessionId);
    }).catch(() => {});
    return () => { active = false; };
  }, [sessionId, drivePort]);
  const reloadPins = useCallback(async (targetSessionId: string, baseline: ReadonlyMap<string, number>) => {
    if (!drivePort.listPins) return;
    try {
      const loaded = await drivePort.listPins({ expectedSessionId: targetSessionId });
      if (current.current !== targetSessionId) return;
      setSnapshot((state) => mergeLoadedPins(state, targetSessionId, loaded, baseline, versions.current));
    } catch {
      // A failed refresh keeps the pins already on screen.
    }
  }, [drivePort]);
  const askDefaults = useCallback(async (targetSessionId: string) => {
    const state = defaults.current;
    if (!drivePort.applyDefaultPins || state.asking || state.sessionId !== targetSessionId) return;
    state.asking = true;
    do {
      state.retry = false;
      const baseline = new Map(versions.current);
      try {
        const result = await drivePort.applyDefaultPins({ expectedSessionId: targetSessionId });
        if (defaults.current !== state || current.current !== targetSessionId) return;
        state.pending = result.pending;
        if (result.changed) await reloadPins(targetSessionId, baseline);
      } catch {
        state.pending = true;
      }
      if (defaults.current !== state || current.current !== targetSessionId) return;
    } while (state.retry);
    state.asking = false;
  }, [drivePort, reloadPins]);
  useEffect(() => {
    if (!sessionId || loadedSession !== sessionId || !drivePort.applyDefaultPins) return;
    const state = defaults.current;
    if (state.sessionId !== sessionId || state.started) return;
    state.started = true;
    void askDefaults(sessionId);
  }, [sessionId, loadedSession, drivePort.applyDefaultPins, askDefaults]);
  useEffect(() => {
    if (!sessionId || !drivePort.subscribeChanges || !drivePort.applyDefaultPins) return;
    let active = true;
    const unsubscribe = drivePort.subscribeChanges({ expectedSessionId: sessionId }, (event) => {
      const state = defaults.current;
      if (!active || current.current !== sessionId || state.sessionId !== sessionId || !state.started || !event.parents.includes(null)) return;
      if (state.asking) state.retry = true;
      else if (state.pending) void askDefaults(sessionId);
    });
    return () => { active = false; unsubscribe(); };
  }, [sessionId, drivePort.subscribeChanges, drivePort.applyDefaultPins, askDefaults]);
  const update = useCallback(async (entries: LocalPin[], pinning: boolean) => {
    if (!sessionId) return;
    if (!entries.length) return;
    const ids = new Set(entries.map((entry) => entry.entryId));
    const operationVersions = new Map(entries.map((entry) => {
      const version = (versions.current.get(entry.entryId) ?? 0) + 1;
      versions.current.set(entry.entryId, version);
      return [entry.entryId, version];
    }));
    const previous = pins.filter((pin) => ids.has(pin.entryId));
    setSnapshot((state) => ({ sessionId, pins: [...(pinning ? entries : []), ...(state.sessionId === sessionId ? state.pins : []).filter((pin) => !ids.has(pin.entryId))] }));
    const results = await Promise.allSettled(entries.map((pin) => {
      const key = `${sessionId}:${pin.entryId}`;
      const prior = pending.current.get(key) ?? Promise.resolve();
      const operation = prior.catch(() => {}).then(() => pinning
        ? drivePort.pinEntry!({ expectedSessionId: sessionId, pin })
        : drivePort.unpinEntry!({ expectedSessionId: sessionId, entryId: pin.entryId }));
      pending.current.set(key, operation);
      void operation.finally(() => { if (pending.current.get(key) === operation) pending.current.delete(key); }).catch(() => {});
      return operation;
    }));
    if (current.current !== sessionId) return;
    const failed = new Set<string>();
    let failureReason: unknown;
    entries.forEach((entry, index) => {
      const result = results[index];
      if (result?.status === "rejected" && versions.current.get(entry.entryId) === operationVersions.get(entry.entryId)) {
        if (!failed.has(entry.entryId)) failureReason = result.reason;
        failed.add(entry.entryId);
      }
    });
    if (failed.size) {
      setSnapshot((state) => ({ sessionId, pins: [...previous.filter((pin) => failed.has(pin.entryId)), ...state.pins.filter((pin) => !failed.has(pin.entryId))] }));
      // CONS-R7 / UX-01: a rolled-back pin/unpin is surfaced through the existing write-error channel.
      onWriteError?.(failureReason);
    }
  }, [sessionId, drivePort, pins, onWriteError]);
  const pinEntries = useCallback((entries: DriveEntry[], parentId: string | null) => {
    // CONS-R11: capture the drive entry's size/modified at pin time so the pinned page can show
    // known metadata (the pin snapshot itself carries none).
    const now = new Date();
    setKnownMeta((prev) => {
      const next = new Map(prev);
      for (const entry of entries) next.set(entry.id, { sizeLabel: formatEntrySize(entry), modifiedLabel: formatEntryModified(entry, now) });
      return next;
    });
    return update(entries.map((entry) => ({ entryId: entry.id, parentId, name: entry.name, entryKind: entry.kind, category: entry.category, pinnedAt: Date.now() })), true);
  }, [update]);
  const unpinEntries = useCallback((ids: string[]) => update(pins.filter((pin) => ids.includes(pin.entryId)), false), [update, pins]);
  const pinnedIds = useMemo(() => new Set(pins.map((pin) => pin.entryId)) as ReadonlySet<string>, [pins]);
  return { pins, pinnedIds, knownMeta, pinEntries, unpinEntries };
}
