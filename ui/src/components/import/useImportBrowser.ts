import { useCallback, useEffect, useRef, useState } from "react";
import { useCursorPagination } from "../useCursorPagination";
import { FOLDER_PICKER_SEARCH_DELAY_MS } from "../FolderPickerDialog";
import type { SharedDriveEntry as DriveEntry } from "../SharedDriveEntry";

interface MembershipPort { entryMemberships(input: { expectedSessionId: string; entryIds: string[] }): Promise<{ entryId: string; collectionIds: string[] }[]> }

export interface DriveListInput {
  parentId: string | null; cursor?: string | null; filterCategory?: "all" | "folder" | "file" | "video" | null;
  sortField?: "name" | "modifiedAt" | "sizeBytes" | null; sortDirection?: "asc" | "desc" | null;
  foldersFirst?: boolean | null; expectedSessionId: string; localOnly?: boolean;
}
export interface DriveListOutput { items: DriveEntry[]; nextCursor: string | null }

export interface ImportSearchHit {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveEntry["category"];
  sizeBytes: number | null;
  modifiedAt: string | null;
  starred: boolean;
  parentId: string | null;
  locationLabel?: string;
  ancestorIds?: readonly string[];
}
export interface ImportSearchInput {
  keyword: string;
  cursor?: string | null;
  expectedSessionId: string;
}
export interface ImportSearchOutput {
  items: ImportSearchHit[];
  nextCursor: string | null;
}

export interface ImportFolder { id: string | null; name: string }
export interface ImportRow extends DriveEntry { member: boolean; memberPending?: boolean; locationLabel?: string; parentId?: string | null }
export interface ImportLabels {
  rootLabel: string;
  missingNotice: (count: number) => string;
  backAria: string;
  backToFolder: string;
  cancel: string;
  retry: string;
  confirmSelected: (count: number) => string;
  dialogTitle: (collectionName: string) => string;
  listAria: string;
  crumbsAria: string;
  searchAria: string;
  searchPlaceholder: string;
  clearSearchAria: string;
  searching: string;
  loadingFolder: string;
  emptyFolder: string;
  searchResults: (query: string) => string;
  noMatches: (query: string) => string;
  appendStopped: string;
  folder: string;
  folderWithCount: (count: number) => string;
  memberInLibrary: string;
  memberInCollection: string;
  sizeUnknown: string;
  enterFolder: (name: string) => string;
  selectItem: (name: string) => string;
  unselectItem: (name: string) => string;
  selectAction: string;
  unselectAction: string;
  memberItemAria: (name: string, foldersOnly: boolean) => string;
  trayAria: (selected: number, folders: number) => string;
  trayPrefix: string;
  trayMiddle: string;
  traySuffix: string;
  pathRoot: string;
  imported: (count: number) => string;
  importFailed: string;
  collectionGone: string;
  membershipFailed: string;
  undo: string;
  undoFailed: string;
}

export interface ImportBrowserOptions {
  open: boolean;
  port?: Pick<MembershipPort, "entryMemberships">;
  listDirectory: (input: DriveListInput) => Promise<DriveListOutput>;
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  sessionId: string;
  accountKey: string;
  collectionId: string;
  labels: ImportLabels;
  foldersOnly?: boolean;
  getMembers?: (input: { expectedSessionId: string; entryIds: string[] }) => Promise<string[]>;
}

type LoadStatus = "loading" | "ready" | "error";

export function useImportBrowser({ open, port, listDirectory, searchDrive, sessionId, accountKey, collectionId, labels, foldersOnly = false, getMembers }: ImportBrowserOptions) {
  const { rootLabel, missingNotice } = labels;
  const [path, setPath] = useState<ImportFolder[]>([{ id: null, name: rootLabel }]);
  const [rows, setRows] = useState<ImportRow[]>([]);
  const [selected, setSelected] = useState<Map<string, DriveEntry>>(() => new Map());
  const [loadStatus, setLoadStatus] = useState<LoadStatus>("loading");
  const [notice, setNotice] = useState("");
  const [failedLookupIds, setFailedLookupIds] = useState<readonly string[]>([]);
  const [epoch, setEpoch] = useState(0);
  const [focusId, setFocusId] = useState<string | null>(null);
  const [searchQuery, setSearchQueryState] = useState("");
  const [committedQuery, setCommittedQuery] = useState("");
  const activeScopeRef = useRef("");
  const executedRef = useRef<string | null>(null);
  const mountedRef = useRef(true);
  const pathRef = useRef(path);
  pathRef.current = path;
  const selectedOriginRef = useRef(new Map<string, string | null>());
  const networkIdsRef = useRef(new Map<string, Set<string>>());
  const current = path.at(-1) ?? { id: null, name: rootLabel };
  const trimmedQuery = committedQuery.trim();
  const isRemoteSearching = Boolean(searchDrive && trimmedQuery);
  const scopeKey = JSON.stringify([open, sessionId, accountKey, collectionId, isRemoteSearching ? `search:${trimmedQuery}` : current.id, epoch]);
  activeScopeRef.current = scopeKey;
  const {
    nextCursor,
    appendStatus,
    runFirst,
    loadMore: loadMorePage,
    reset: resetPagination,
    invalidate,
  } = useCursorPagination({ scopeKey });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      invalidate();
    };
  }, [invalidate]);

  const clearFolderState = useCallback(() => {
    setRows([]); resetPagination(); setLoadStatus("loading"); setNotice("");
  }, [resetPagination]);

  useEffect(() => {
    const trimmed = searchQuery.trim();
    if (!trimmed) {
      setCommittedQuery("");
      return;
    }
    const timer = window.setTimeout(() => setCommittedQuery(trimmed), foldersOnly ? FOLDER_PICKER_SEARCH_DELAY_MS : 180);
    return () => window.clearTimeout(timer);
  }, [foldersOnly, searchQuery]);

  const setSearchQuery = useCallback((value: string) => {
    setSearchQueryState(value);
    if (!value.trim()) setCommittedQuery("");
  }, []);

  const readPage = useCallback(async (parentId: string | null, cursor?: string | null, localOnly?: boolean) => {
    const page = await listDirectory({ parentId, cursor, expectedSessionId: sessionId, localOnly, sortField: "name", sortDirection: "asc", foldersFirst: true });
    return foldersOnly ? { ...page, items: page.items.filter((entry) => entry.kind === "folder") } : page;
  }, [foldersOnly, listDirectory, sessionId]);

  const readSearchPage = useCallback(async (keyword: string, cursor?: string | null) => {
    if (!searchDrive) return { items: [] as ImportRow[], nextCursor: null };
    const page = await searchDrive({ keyword, cursor, expectedSessionId: sessionId });
    return {
      items: page.items.filter((hit) => !foldersOnly || hit.kind === "folder").map((hit) => ({
        id: hit.id,
        name: hit.name,
        kind: hit.kind,
        category: hit.category,
        sizeBytes: hit.sizeBytes,
        modifiedAt: hit.modifiedAt,
        starred: hit.starred,
        member: false,
        locationLabel: hit.locationLabel,
        parentId: hit.parentId,
      })),
      nextCursor: page.nextCursor,
    };
  }, [foldersOnly, searchDrive, sessionId]);

  const lookUpMembers = useCallback((ids: readonly string[], scope: string) => {
    const lookedUp = new Set(ids);
    setFailedLookupIds((old) => old.filter((id) => !lookedUp.has(id)));
    const lookup = getMembers
      ? getMembers({ expectedSessionId: sessionId, entryIds: [...ids] }).then((memberIds) => ids.map((entryId) => ({ entryId, collectionIds: memberIds.includes(entryId) ? [collectionId] : [] })))
      : port?.entryMemberships({ expectedSessionId: sessionId, entryIds: [...ids] });
    void Promise.resolve(lookup ?? []).then((membershipRows) => {
      if (!mountedRef.current || activeScopeRef.current !== scope) return;
      const members = new Set(membershipRows.filter((item) => item.collectionIds.includes(collectionId)).map((item) => item.entryId));
      setRows((old) => old.map((row) => lookedUp.has(row.id) ? { ...row, member: members.has(row.id), memberPending: false } : row));
      if (members.size > 0) {
        setSelected((old) => {
          let changed = false;
          for (const id of members) {
            if (old.has(id)) changed = true;
          }
          if (!changed) return old;
          const next = new Map(old);
          for (const id of members) {
            next.delete(id);
            selectedOriginRef.current.delete(id);
          }
          return next;
        });
      }
    }).catch(() => {
      if (!mountedRef.current || activeScopeRef.current !== scope) return;
      // Membership badges are supplemental in collection mode. Library mode keeps the rows
      // disabled and offers to repeat the lookup.
      if (foldersOnly) setFailedLookupIds((old) => [...old, ...ids]);
      else setRows((old) => old.map((row) => lookedUp.has(row.id) ? { ...row, memberPending: false } : row));
    });
  }, [collectionId, foldersOnly, getMembers, port, sessionId]);

  const mergeRows = useCallback(async (page: { items: Array<DriveEntry & { locationLabel?: string; parentId?: string | null }>; nextCursor: string | null }, scope: string, append: boolean, revalidated: boolean) => {
    const ids = page.items.map((entry) => entry.id);
    if (!mountedRef.current || activeScopeRef.current !== scope) return;
    // Publish directory rows before the membership lookup so the local-first paint is not
    // held behind a second IPC. The membership result then annotates this same page.
    // F09: in library (foldersOnly) mode, keep selection disabled until membership settles.
    const pendingMembership = Boolean(foldersOnly && ids.length > 0 && (getMembers || port));
    setRows((old) => {
      const known = new Map((append ? old : []).map((row) => [row.id, row]));
      for (const entry of page.items) known.set(entry.id, { ...entry, member: false, memberPending: pendingMembership });
      return [...known.values()];
    });
    if (ids.length) lookUpMembers(ids, scope);
    if (revalidated) {
      const found = networkIdsRef.current.get(scope) ?? new Set<string>();
      ids.forEach((id) => found.add(id)); networkIdsRef.current.set(scope, found);
      if (page.nextCursor === null) {
        const parent = pathRef.current.at(-1)?.id ?? null;
        const missing = [...selectedOriginRef.current].filter(([id, origin]) => origin === parent && !found.has(id)).map(([id]) => id);
        if (missing.length) {
          setSelected((old) => { const next = new Map(old); missing.forEach((id) => next.delete(id)); return next; });
          missing.forEach((id) => selectedOriginRef.current.delete(id));
          setNotice(missingNotice(missing.length));
        }
        networkIdsRef.current.delete(scope);
      }
    }
    setLoadStatus("ready");
  }, [foldersOnly, getMembers, lookUpMembers, missingNotice, port]);

  useEffect(() => {
    if (!open || executedRef.current === scopeKey) return;
    executedRef.current = scopeKey;
    const scope = scopeKey;
    if (isRemoteSearching) {
      setRows([]);
      resetPagination();
      setLoadStatus("loading");
      void runFirst(
        () => readSearchPage(trimmedQuery, undefined),
        {
          onPage: (page) => {
            void mergeRows(page, scope, false, false);
          },
          onError: () => {
            if (activeScopeRef.current === scope) setLoadStatus("error");
          },
        },
      );
      return;
    }
    const parentId = current.id;
    void runFirst(
      async () => {
        const local = await readPage(parentId, undefined, true);
        await mergeRows(local, scope, false, false);
        if (!mountedRef.current || activeScopeRef.current !== scope) {
          return { items: [], nextCursor: null };
        }
        // Local rows paint synchronously before network revalidation begins. Existing rows stay visible.
        if (!local.items.length) setLoadStatus("loading");
        networkIdsRef.current.set(scope, new Set());
        return readPage(parentId, undefined, false);
      },
      {
        onPage: (page) => {
          void mergeRows(page, scope, false, true);
        },
        onError: () => {
          if (activeScopeRef.current === scope) setLoadStatus((old) => old === "ready" && rows.length ? old : "error");
        },
      },
    );
  }, [open, scopeKey, isRemoteSearching, trimmedQuery, current.id, readPage, readSearchPage, mergeRows, resetPagination, rows.length, runFirst]);

  const loadMore = useCallback(() => {
    if (appendStatus !== "idle") return;
    const scope = scopeKey;
    if (isRemoteSearching) {
      void loadMorePage(
        (cursor) => readSearchPage(trimmedQuery, cursor),
        {
          onPage: (page) => {
            void mergeRows(page, scope, true, false);
          },
        },
      );
      return;
    }
    void loadMorePage(
      (cursor) => readPage(current.id, cursor, false),
      {
        onPage: (page) => {
          void mergeRows(page, scope, true, true);
        },
      },
    );
  }, [appendStatus, current.id, isRemoteSearching, trimmedQuery, mergeRows, readPage, readSearchPage, loadMorePage, scopeKey]);

  const toggle = useCallback((entry: ImportRow) => {
    setSelected((old) => {
      const next = new Map(old);
      if (next.has(entry.id)) { next.delete(entry.id); selectedOriginRef.current.delete(entry.id); }
      else { next.set(entry.id, entry); selectedOriginRef.current.set(entry.id, entry.parentId ?? current.id); }
      return next;
    });
  }, [current.id]);

  const enter = useCallback((folder: DriveEntry) => {
    setFocusId(folder.id);
    if (searchQuery.trim()) {
      setSearchQueryState("");
      setCommittedQuery("");
      setPath([{ id: null, name: rootLabel }, { id: folder.id, name: folder.name }]);
    } else {
      setPath((old) => [...old, { id: folder.id, name: folder.name }]);
    }
    clearFolderState();
    setEpoch((old) => old + 1);
  }, [clearFolderState, rootLabel, searchQuery]);
  const back = useCallback((toIndex?: number) => {
    setSearchQueryState("");
    setCommittedQuery("");
    setPath((old) => {
      const target = toIndex === undefined ? Math.max(0, old.length - 2) : toIndex;
      const returnFocus = old[target + 1]?.id ?? null;
      setFocusId(returnFocus); return old.slice(0, target + 1);
    }); clearFolderState(); setEpoch((old) => old + 1);
  }, [clearFolderState]);
  const retry = useCallback(() => { setLoadStatus("loading"); executedRef.current = null; setEpoch((old) => old + 1); }, []);
  const reset = useCallback(() => {
    setSearchQueryState(""); setCommittedQuery("");
    setPath([{ id: null, name: rootLabel }]); setSelected(new Map()); selectedOriginRef.current.clear();
    setFocusId(null); clearFolderState(); networkIdsRef.current.clear(); setEpoch((old) => old + 1); executedRef.current = null;
  }, [clearFolderState, rootLabel]);

  useEffect(() => { if (!open) reset(); }, [open, reset]);

  const isSearching = Boolean(searchQuery.trim());
  const visibleRows = !searchDrive && searchQuery.trim()
    ? rows.filter((row) => row.name.toLowerCase().includes(searchQuery.trim().toLowerCase()))
    : rows;
  // A lookup that has answered since has settled its rows, so only waiting rows count.
  const unsettledIds = failedLookupIds.filter((id) => rows.some((row) => row.id === id && row.memberPending));
  const retryMembers = () => lookUpMembers(unsettledIds, scopeKey);
  const selectedParent = useCallback((entryId: string) => selectedOriginRef.current.get(entryId) ?? null, [selected]);
  return {
    path, rows: visibleRows, selected, nextCursor, loadStatus, appendStatus, notice, setNotice, membersFailed: unsettledIds.length > 0, retryMembers,
    focusId, setFocusId, searchQuery, setSearchQuery, isSearching,
    loadMore, toggle, enter, back, reset, retry, selectedParent, scopeKey,
  };
}
