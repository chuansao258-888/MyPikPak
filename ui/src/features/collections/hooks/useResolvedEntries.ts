import { useEffect, useMemo, useState } from "react";
import type { CollectionItem } from "../../../domain/collections";
import type { DriveEntry } from "../../../domain/drive";
import { isMissingEntryError } from "../../../domain/portError";
import { filterCollectionEntries, sortCollectionEntries, type CollectionSortDirection, type CollectionSortField } from "../collectionItems";

interface EntryLookupPort {
  getEntry?: (input: { entryId: string; expectedSessionId: string; localOnly?: boolean }) => Promise<DriveEntry>;
}

interface Options {
  items: CollectionItem[];
  activeId: string | null;
  sessionId: string;
  accountLabel?: string;
  drivePort: EntryLookupPort;
  filter: string;
  sortField: CollectionSortField;
  sortDirection: CollectionSortDirection;
}

export function useResolvedEntries({ items, activeId, sessionId, accountLabel, drivePort, filter, sortField, sortDirection }: Options) {
  const [resolved, setResolved] = useState<Record<string, DriveEntry | "missing">>({});
  const [retry, setRetry] = useState(0);
  const [batchNames, setBatchNames] = useState<Record<string, string>>({});
  useEffect(() => {
    let cancelled = false;
    setResolved({});
    const ids = items.filter((item) => !item.entry).map((item) => item.entryId);
    const lookup = async () => {
      if (!drivePort.getEntry) return;
      for (let i = 0; i < ids.length && !cancelled; i += 8) {
        const batch = await Promise.all(ids.slice(i, i + 8).map(async (id) => {
          try {
            const entry = await drivePort.getEntry!({ expectedSessionId: sessionId, entryId: id });
            return [id, entry] as const;
          } catch (error) {
            return isMissingEntryError(error) ? [id, "missing"] as const : null;
          }
        }));
        if (cancelled) return;
        const resolvedBatch = batch.filter((item) => item !== null);
        if (resolvedBatch.length > 0) {
          setResolved((old) => {
            const next = { ...old };
            for (const [id, entry] of resolvedBatch) next[id] = entry;
            return next;
          });
        }
      }
    };
    void lookup();
    return () => { cancelled = true; };
  }, [items, activeId, sessionId, drivePort, retry]);
  useEffect(() => { setBatchNames({}); }, [activeId, sessionId, accountLabel]);
  const addedAt = useMemo(
    () => new Map(items.map((item) => [item.entryId, item.addedAtMs])),
    [items],
  );
  const entries = useMemo(() => items.flatMap((item) => {
    const entry = item.entry ?? resolved[item.entryId];
    if (!entry || entry === "missing") return [];
    return [batchNames[entry.id] ? { ...entry, name: batchNames[entry.id]! } : entry];
  }), [items, resolved, batchNames]);
  const visibleEntries = useMemo(
    () => sortCollectionEntries(
      filterCollectionEntries(entries, filter),
      sortField,
      sortDirection,
      addedAt,
    ),
    [entries, filter, sortField, sortDirection, addedAt],
  );
  const missing = useMemo(
    () => items.filter((item) => !item.entry && resolved[item.entryId] === "missing"),
    [items, resolved],
  );
  const unknown = useMemo(
    () => items.filter((item) => !item.entry && !resolved[item.entryId]),
    [items, resolved],
  );
  return { resolved, retry, setRetry, batchNames, setBatchNames, addedAt, entries, visibleEntries, missing, unknown };
}
