import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { formatEntryModified, formatEntrySize } from "../format";
import type { DriveEntry, DrivePort, LocalPin } from "../state/types";

export function useLocalPins(
  sessionId: string | undefined,
  drivePort: DrivePort,
  /** CONS-R7 / UX-01: invoked once per operation that rolled back, so the caller can show the page error. */
  onWriteError?: (error: unknown) => void,
) {
  const [snapshot, setSnapshot] = useState<{ sessionId: string; pins: LocalPin[] }>({ sessionId: "", pins: [] });
  // CONS-R11: size/modified captured from the drive entry at pin time; the pin snapshot carries none.
  const [knownMeta, setKnownMeta] = useState<ReadonlyMap<string, { sizeLabel: string; modifiedLabel: string }>>(() => new Map());
  const current = useRef(sessionId);
  const versions = useRef(new Map<string, number>());
  const pending = useRef(new Map<string, Promise<void>>());
  current.current = sessionId;
  const pins = snapshot.sessionId === sessionId ? snapshot.pins : [];
  useEffect(() => {
    if (!sessionId || !drivePort.listPins) return;
    let active = true;
    const initialVersions = new Map(versions.current);
    setSnapshot({ sessionId, pins: [] });
    void drivePort.listPins({ expectedSessionId: sessionId }).then((loaded) => {
      if (active) setSnapshot((state) => {
        const changed = (id: string) => versions.current.get(id) !== initialVersions.get(id);
        return { sessionId, pins: [...(state.sessionId === sessionId ? state.pins.filter((pin) => changed(pin.entryId)) : []), ...loaded.filter((pin) => !changed(pin.entryId))] };
      });
    }).catch(() => {});
    return () => { active = false; };
  }, [sessionId, drivePort]);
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
