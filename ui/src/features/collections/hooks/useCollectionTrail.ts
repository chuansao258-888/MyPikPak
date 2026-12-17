import { useEffect, useRef, useState } from "react";
import type { DriveEntry } from "../../../domain/drive";
import { newRequestId } from "../../../domain/id";
import { zhCN } from "../../../locales/zh-CN";

export type TrailDetail = DriveEntry & { locationPath?: readonly { id: string | null }[] };
type ReadTrailEntry = (id: string) => Promise<TrailDetail>;
type TrailItem = { entry: DriveEntry; parentId?: string | null; work: boolean };
type Route = { scope: string; items: TrailItem[] };
type HistoryEntry = { key: string; scope: string; collectionId: string | null; length: number };

export function useCollectionTrail(scope: string, collectionId: string | null, read: ReadTrailEntry | undefined, onRestoreCollection: (id: string | null) => void) {
  const [route, setRoute] = useState<Route>(() => ({ scope, items: [] }));
  const [notice, setNotice] = useState("");
  const current = useRef(route);
  const pending = useRef(0);
  const marker = useRef(newRequestId());
  const restoring = useRef(false);
  const items = route.scope === scope ? route.items : [];
  const historyState = (length: number) => ({
    ...window.history.state,
    mpCinemaTrail: { key: marker.current, scope, collectionId, length } satisfies HistoryEntry,
  });
  const update = (next: TrailItem[], message = "") => {
    const value = { scope, items: next };
    current.current = value;
    setRoute(value);
    setNotice(message);
  };
  useEffect(() => {
    window.history.replaceState(historyState(0), "");
    return () => { pending.current++; };
  }, []);

  useEffect(() => {
    if (current.current.scope !== scope) {
      pending.current++;
      update([]);
      if (restoring.current) restoring.current = false;
      else window.history.pushState(historyState(0), "");
    }
  }, [scope]);

  useEffect(() => {
    const pop = (event: PopStateEvent) => {
      pending.current++;
      const active = current.current;
      const target = event.state?.mpCinemaTrail as HistoryEntry | undefined;
      if (target?.key === marker.current && target.scope === scope) {
        update(active.items.slice(0, target.length));
        return;
      }
      update([]);
      const id = target?.key === marker.current ? target.collectionId : null;
      if (id === collectionId) return;
      restoring.current = true;
      onRestoreCollection(id);
    };
    window.addEventListener("popstate", pop);
    return () => window.removeEventListener("popstate", pop);
  }, [scope, collectionId, onRestoreCollection]);

  const open = async (entry: DriveEntry, isWork: () => Promise<boolean>) => {
    const sequence = ++pending.current;
    const before = current.current;
    const [work, detail] = await Promise.all([isWork(), read?.(entry.id).catch(() => undefined)]);
    if (sequence !== pending.current || before !== current.current || before.scope !== scope) return;
    const parentId = before.items.at(-1)?.entry.id ?? detail?.locationPath?.at(-1)?.id;
    window.history.pushState(historyState(before.items.length + 1), "");
    update([...before.items, { entry: detail ?? entry, parentId, work }]);
  };

  const truncate = (length: number) => {
    if (length === items.length) return;
    pending.current++;
    update(items.slice(0, length));
  };

  const back = () => {
    const target = window.history.state?.mpCinemaTrail as HistoryEntry | undefined;
    if (target?.key === marker.current && target.scope === scope && target.length >= items.length && collectionId) {
      window.history.go(-(target.length - items.length + 1));
    }
    else if (items.length) truncate(items.length - 1);
    else { pending.current++; onRestoreCollection(null); }
  };

  const refresh = async (parents: readonly (string | null)[]) => {
    if (!read || !items.some(({ entry, parentId }) => parents.includes(entry.id) || (parentId !== undefined && parents.includes(parentId)))) return;
    const before = current.current;
    const sequence = ++pending.current;
    const details = await Promise.all(items.map(async ({ entry }) => {
      try {
        return await read(entry.id);
      } catch (error) {
        const code = (error as { code?: string })?.code;
        return code === "drive_not_found" || code === "not_found" ? null : undefined;
      }
    }));
    if (before !== current.current || sequence !== pending.current) return;
    const next: TrailItem[] = [];
    for (const [index, item] of items.entries()) {
      const detail = details[index];
      if (detail === undefined) return;
      const parent = detail?.locationPath?.at(-1)?.id;
      if (!detail || (item.parentId !== undefined && parent !== undefined && item.parentId !== parent)) {
        update(next, zhCN.collections.trailEntryMissing);
        return;
      }
      next.push({ ...item, parentId: item.parentId === undefined ? parent : item.parentId, entry: detail.name === item.entry.name ? item.entry : detail });
    }
    if (next.some((item, index) => item.entry !== items[index]?.entry)) update(next);
    else if (notice) update(next);
  };

  return { items, notice, open, truncate, back, refresh };
}
