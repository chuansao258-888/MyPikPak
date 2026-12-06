import { useCallback, useEffect, useRef, useState } from "react";
import type { CollectionsPort } from "../../../../domain/collections";
import type { DriveEntry } from "../../../../domain/drive";

export interface DriveListInput {
  parentId: string | null; cursor?: string | null; filterCategory?: "all" | "folder" | "file" | "video" | null;
  sortField?: "name" | "modifiedAt" | "sizeBytes" | null; sortDirection?: "asc" | "desc" | null;
  foldersFirst?: boolean | null; expectedSessionId: string; localOnly?: boolean;
}
export interface DriveListOutput { items: DriveEntry[]; nextCursor: string | null }

export interface ImportFolder { id: string | null; name: string }
export interface ImportRow extends DriveEntry { member: boolean }
export interface ImportBrowserOptions {
  open: boolean;
  port: Pick<CollectionsPort, "entryMemberships">;
  listDirectory: (input: DriveListInput) => Promise<DriveListOutput>;
  sessionId: string;
  accountKey: string;
  collectionId: string;
  rootLabel?: string;
}

type LoadStatus = "loading" | "ready" | "error";
type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

export function useImportBrowser({ open, port, listDirectory, sessionId, accountKey, collectionId, rootLabel = "全部文件" }: ImportBrowserOptions) {
  const [path, setPath] = useState<ImportFolder[]>([{ id: null, name: rootLabel }]);
  const [rows, setRows] = useState<ImportRow[]>([]);
  const [selected, setSelected] = useState<Map<string, DriveEntry>>(() => new Map());
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [seenCursors, setSeenCursors] = useState<string[]>([]);
  const [loadStatus, setLoadStatus] = useState<LoadStatus>("loading");
  const [appendStatus, setAppendStatus] = useState<AppendStatus>("idle");
  const [notice, setNotice] = useState("");
  const [epoch, setEpoch] = useState(0);
  const [focusId, setFocusId] = useState<string | null>(null);
  const inFlightRef = useRef<string | null>(null);
  const activeScopeRef = useRef("");
  const executedRef = useRef<string | null>(null);
  const mountedRef = useRef(true);
  const pathRef = useRef(path);
  pathRef.current = path;
  const selectedOriginRef = useRef(new Map<string, string | null>());
  const networkIdsRef = useRef(new Map<string, Set<string>>());
  const cursorByScopeRef = useRef(new Map<string, string>());
  const current = path.at(-1) ?? { id: null, name: rootLabel };
  const scopeKey = JSON.stringify([open, sessionId, accountKey, collectionId, current.id, epoch]);
  activeScopeRef.current = scopeKey;

  useEffect(() => { mountedRef.current = true; return () => { mountedRef.current = false; }; }, []);

  const clearFolderState = useCallback(() => {
    setRows([]); setNextCursor(null); setSeenCursors([]); setLoadStatus("loading"); setAppendStatus("idle"); setNotice("");
  }, []);

  const readPage = useCallback(async (parentId: string | null, cursor?: string | null, localOnly?: boolean) => {
    const page = await listDirectory({ parentId, cursor, expectedSessionId: sessionId, localOnly, sortField: "name", sortDirection: "asc", foldersFirst: true });
    return page;
  }, [listDirectory, sessionId]);

  const mergeRows = useCallback(async (page: DriveListOutput, scope: string, append: boolean, revalidated: boolean) => {
    const ids = page.items.map((entry) => entry.id);
    if (!mountedRef.current || activeScopeRef.current !== scope) return;
    // Publish directory rows before the membership lookup so the local-first paint is not
    // held behind a second IPC. The membership result then annotates this same page.
    setRows((old) => {
      const known = new Map((append ? old : []).map((row) => [row.id, row]));
      for (const entry of page.items) known.set(entry.id, { ...entry, member: false });
      return [...known.values()];
    });
    if (ids.length) {
      void port.entryMemberships({ expectedSessionId: sessionId, entryIds: ids }).then((membershipRows) => {
        if (!mountedRef.current || activeScopeRef.current !== scope) return;
        const members = new Set(membershipRows.filter((item) => item.collectionIds.includes(collectionId)).map((item) => item.entryId));
        setRows((old) => old.map((row) => ids.includes(row.id) ? { ...row, member: members.has(row.id) } : row));
      }).catch(() => { /* Membership badges are supplemental; keep the directory browsable. */ });
    }
    if (revalidated) {
      const found = networkIdsRef.current.get(scope) ?? new Set<string>();
      ids.forEach((id) => found.add(id)); networkIdsRef.current.set(scope, found);
      if (page.nextCursor === null) {
        const parent = pathRef.current.at(-1)?.id ?? null;
        const missing = [...selectedOriginRef.current].filter(([id, origin]) => origin === parent && !found.has(id)).map(([id]) => id);
        if (missing.length) {
          setSelected((old) => { const next = new Map(old); missing.forEach((id) => next.delete(id)); return next; });
          missing.forEach((id) => selectedOriginRef.current.delete(id));
          setNotice(`${missing.length} 项已不在原位置，已取消选择`);
        }
        networkIdsRef.current.delete(scope);
      }
    }
    setNextCursor(page.nextCursor);
    const usedCursor = cursorByScopeRef.current.get(scope);
    setSeenCursors((old) => append && usedCursor ? [...old, usedCursor] : []);
    setLoadStatus("ready");
    setAppendStatus(page.nextCursor === null ? "exhausted" : "idle");
  }, [collectionId, port, sessionId]);

  useEffect(() => {
    if (!open || executedRef.current === scopeKey) return;
    executedRef.current = scopeKey;
    const scope = scopeKey;
    const parentId = current.id;
    inFlightRef.current = scope;
    void (async () => {
      try {
        const local = await readPage(parentId, undefined, true);
        await mergeRows(local, scope, false, false);
        if (activeScopeRef.current !== scope) return;
        // Local rows paint synchronously before network revalidation begins. Existing rows stay visible.
        if (!local.items.length) setLoadStatus("loading");
        networkIdsRef.current.set(scope, new Set());
        const network = await readPage(parentId, undefined, false);
        await mergeRows(network, scope, false, true);
      } catch {
        if (activeScopeRef.current === scope) setLoadStatus((old) => old === "ready" && rows.length ? old : "error");
      } finally { if (inFlightRef.current === scope) inFlightRef.current = null; }
    })();
  }, [open, scopeKey, current.id, readPage, mergeRows, rows.length]);

  const loadMore = useCallback(() => {
    if (nextCursor === null || inFlightRef.current === scopeKey || appendStatus !== "idle") return;
    const cursor = nextCursor;
    if (seenCursors.includes(cursor)) { setNextCursor(null); setAppendStatus("stopped"); return; }
    const scope = scopeKey; inFlightRef.current = scope; cursorByScopeRef.current.set(scope, cursor); setAppendStatus("loading");
    void readPage(current.id, cursor, false).then((page) => mergeRows(page, scope, true, true), () => {
      if (activeScopeRef.current === scope) setAppendStatus("error");
    }).finally(() => { if (inFlightRef.current === scope) inFlightRef.current = null; });
  }, [appendStatus, current.id, mergeRows, nextCursor, readPage, scopeKey, seenCursors]);

  const toggle = useCallback((entry: DriveEntry) => {
    setSelected((old) => {
      const next = new Map(old);
      if (next.has(entry.id)) { next.delete(entry.id); selectedOriginRef.current.delete(entry.id); }
      else { next.set(entry.id, entry); selectedOriginRef.current.set(entry.id, current.id); }
      return next;
    });
  }, [current.id]);

  const enter = useCallback((folder: DriveEntry) => {
    setFocusId(folder.id); setPath((old) => [...old, { id: folder.id, name: folder.name }]); clearFolderState(); setEpoch((old) => old + 1);
  }, [clearFolderState]);
  const back = useCallback((toIndex?: number) => {
    setPath((old) => {
      const target = toIndex === undefined ? Math.max(0, old.length - 2) : toIndex;
      const returnFocus = old[target + 1]?.id ?? null;
      setFocusId(returnFocus); return old.slice(0, target + 1);
    }); clearFolderState(); setEpoch((old) => old + 1);
  }, [clearFolderState]);
  const retry = useCallback(() => { setLoadStatus("loading"); executedRef.current = null; setEpoch((old) => old + 1); }, []);
  const reset = useCallback(() => {
    setPath([{ id: null, name: rootLabel }]); setSelected(new Map()); selectedOriginRef.current.clear();
    setFocusId(null); clearFolderState(); networkIdsRef.current.clear(); setEpoch((old) => old + 1); executedRef.current = null;
  }, [clearFolderState, rootLabel]);

  useEffect(() => { if (!open) reset(); }, [open, reset]);

  const selectedParent = useCallback((entryId: string) => selectedOriginRef.current.get(entryId) ?? null, [selected]);
  return { path, rows, selected, nextCursor, loadStatus, appendStatus, notice, setNotice, focusId, setFocusId, loadMore, toggle, enter, back, reset, retry, selectedParent, scopeKey };
}
