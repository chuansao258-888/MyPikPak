import { useCallback, useEffect, useRef, useState } from "react";
import {
  SEARCH_DISPLAY_KEY,
  type DriveDisplayModesController,
  type DriveSortDirection,
  type DriveSortField,
} from "../../files";
import type { SearchFilter, SearchIndexStatus, SearchPort } from "../state/types";

export interface SearchWorkspaceQuery {
  keyword: string;
  filter: SearchFilter | null;
  token: number;
}

/** FE-NAV-08: a share opened from search returns to whichever page launched it. */
export type SearchNavigationTarget =
  | "files" | "search" | "external" | "recent" | "starred" | "pinned" | "collections"
  | "duplicates" | "history" | "shares" | "transfers" | "trash" | "cloud" | "archive" | "library";

interface UseSearchWorkspaceOptions {
  activePage: string;
  onNavigate: (page: SearchNavigationTarget) => void;
  onClearSearch?: () => void;
  onOpenFolder: (folderId: string | null, folderName?: string | null) => void;
  searchPort?: SearchPort;
  sessionId?: string;
  displayModes?: DriveDisplayModesController;
}

export function useSearchWorkspace({
  activePage,
  onNavigate,
  onClearSearch,
  onOpenFolder,
  searchPort,
  sessionId,
  displayModes,
}: UseSearchWorkspaceOptions) {
  const activeSessionIdRef = useRef<string | null>(sessionId ?? null);
  activeSessionIdRef.current = sessionId ?? null;
  const [searchDraft, setSearchDraft] = useState("");
  const [overlayOpen, setOverlayOpen] = useState(false);
  const [searchHistory, setSearchHistory] = useState<string[]>([]);
  const [indexStatus, setIndexStatus] = useState<SearchIndexStatus | null>(null);
  const [searchFilter, setSearchFilter] = useState<SearchFilter | null>(null);
  const [searchQuery, setSearchQuery] = useState<SearchWorkspaceQuery | null>(null);
  const [shareCodeDialog, setShareCodeDialog] = useState<{
    origin: HTMLElement | null;
    prefill?: { code: string; passcode: string | null } | null;
  } | null>(null);
  const [externalShare, setExternalShare] = useState<{ code: string; passcode: string | null; token: number } | null>(null);
  const [externalReturnPage, setExternalReturnPage] = useState<SearchNavigationTarget>("files");
  const [searchViewMode, setSearchViewModeState] = useState<"grid" | "list">(() =>
    displayModes ? displayModes.resolve(SEARCH_DISPLAY_KEY).viewMode : "grid",
  );
  useEffect(() => {
    if (!displayModes) return;
    setSearchViewModeState(displayModes.resolve(SEARCH_DISPLAY_KEY).viewMode);
  }, [displayModes, displayModes?.version]);
  const setSearchViewMode = useCallback((mode: "grid" | "list") => {
    setSearchViewModeState(mode);
    displayModes?.saveView(SEARCH_DISPLAY_KEY, mode);
  }, [displayModes]);
  const [searchSort, setSearchSortState] = useState<{
    sortField: DriveSortField;
    sortDirection: DriveSortDirection;
    foldersFirst: boolean;
  }>(() => {
    if (!displayModes) {
      return { sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true };
    }
    const resolved = displayModes.resolve(SEARCH_DISPLAY_KEY);
    return {
      sortField: resolved.sortField,
      sortDirection: resolved.sortDirection,
      foldersFirst: resolved.foldersFirst,
    };
  });
  useEffect(() => {
    if (!displayModes) return;
    const resolved = displayModes.resolve(SEARCH_DISPLAY_KEY);
    setSearchSortState({
      sortField: resolved.sortField,
      sortDirection: resolved.sortDirection,
      foldersFirst: resolved.foldersFirst,
    });
  }, [displayModes, displayModes?.version]);
  const searchQueryToken = useRef(0);
  const searchFieldRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setSearchDraft("");
    setOverlayOpen(false);
    setSearchHistory([]);
    setIndexStatus(null);
    setSearchFilter(null);
    setSearchQuery(null);
    setShareCodeDialog(null);
    setExternalShare(null);
    setExternalReturnPage("files");
  }, [sessionId]);

  useEffect(() => {
    if (!searchPort || !sessionId) return;
    const expected = sessionId;
    void searchPort.indexStatus({ expectedSessionId: expected }).then((value) => {
      if (activeSessionIdRef.current === expected) setIndexStatus(value);
    }, () => undefined);
    void searchPort.historyList({ expectedSessionId: expected }).then((keywords) => {
      if (activeSessionIdRef.current === expected) setSearchHistory(keywords);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort, sessionId]);

  useEffect(() => {
    if (!searchPort) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
        // FE-NAV-08: a portaled modal owns focus; do not steal it to the search field.
        if (document.querySelector('[aria-modal="true"]')) return;
        event.preventDefault();
        searchFieldRef.current?.focus();
        setOverlayOpen(true);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [searchPort]);

  const refreshHistory = useCallback(() => {
    const expected = activeSessionIdRef.current;
    if (!searchPort || !expected) return;
    void searchPort.historyList({ expectedSessionId: expected }).then((keywords) => {
      if (activeSessionIdRef.current === expected) setSearchHistory(keywords);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const refreshIndexStatus = useCallback(() => {
    const expected = activeSessionIdRef.current;
    if (!searchPort || !expected) return;
    void searchPort.indexStatus({ expectedSessionId: expected }).then((value) => {
      if (activeSessionIdRef.current === expected) setIndexStatus(value);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const submitSearch = useCallback((keyword: string, filter: SearchFilter | null) => {
    const trimmed = keyword.trim();
    if (!trimmed) return;
    searchQueryToken.current += 1;
    setSearchQuery({ keyword: trimmed, filter, token: searchQueryToken.current });
    setSearchDraft(trimmed);
    setSearchFilter(filter);
    setOverlayOpen(false);
    onNavigate("search");
  }, [onNavigate]);

  const changeSearchFilter = useCallback((filter: SearchFilter | null) => {
    setSearchFilter(filter);
    setSearchQuery((current) => {
      if (!current) return current;
      searchQueryToken.current += 1;
      return { ...current, filter, token: searchQueryToken.current };
    });
  }, []);

  const bumpSearchQuery = useCallback(() => {
    setSearchQuery((current) => {
      if (!current) return current;
      searchQueryToken.current += 1;
      return { ...current, token: searchQueryToken.current };
    });
  }, []);

  const changeSearchSort = useCallback((patch: Partial<{
    sortField: DriveSortField;
    sortDirection: DriveSortDirection;
    foldersFirst: boolean;
  }>) => {
    const current = displayModes
      ? displayModes.resolve(SEARCH_DISPLAY_KEY)
      : { sortField: "modifiedAt" as const, sortDirection: "desc" as const, foldersFirst: true };
    const next = {
      sortField: patch.sortField ?? current.sortField,
      sortDirection: patch.sortDirection ?? current.sortDirection,
      foldersFirst: patch.foldersFirst ?? current.foldersFirst,
    };
    setSearchSortState(next);
    displayModes?.saveSort(SEARCH_DISPLAY_KEY, next);
    if (displayModes?.flush) {
      void displayModes.flush(SEARCH_DISPLAY_KEY).then(bumpSearchQuery, bumpSearchQuery);
    } else {
      bumpSearchQuery();
    }
  }, [bumpSearchQuery, displayModes]);

  const clearSearchDraft = useCallback(() => {
    const hadSearch = activePage === "search" || searchQuery !== null;
    setSearchDraft("");
    setSearchFilter(null);
    setSearchQuery(null);
    if (hadSearch) {
      if (onClearSearch) {
        onClearSearch();
      } else if (activePage === "search") {
        onNavigate("files");
      }
    }
  }, [activePage, onClearSearch, onNavigate, searchQuery]);

  const clearSearchForSidebarNavigation = useCallback(() => {
    if (!searchDraft && !searchQuery && !overlayOpen) return;
    setSearchDraft("");
    setSearchFilter(null);
    setSearchQuery(null);
    setOverlayOpen(false);
  }, [overlayOpen, searchDraft, searchQuery]);

  const runSearchHistoryRemove = useCallback((keyword: string) => {
    const expected = activeSessionIdRef.current;
    if (!searchPort || !expected) return;
    void searchPort.historyRemove({ keyword, expectedSessionId: expected }).then((keywords) => {
      if (activeSessionIdRef.current === expected) setSearchHistory(keywords);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const runSearchHistoryClear = useCallback(() => {
    const expected = activeSessionIdRef.current;
    if (!searchPort || !expected) return;
    void searchPort.historyClear({ expectedSessionId: expected }).then((keywords) => {
      if (activeSessionIdRef.current === expected) setSearchHistory(keywords);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const runSearchRebuild = useCallback(() => {
    const expected = activeSessionIdRef.current;
    if (!searchPort?.rebuild || !expected) return;
    void searchPort.rebuild({ expectedSessionId: expected }).then((value) => {
      if (activeSessionIdRef.current === expected) setIndexStatus(value);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const runSearchCancelRebuild = useCallback(() => {
    const expected = activeSessionIdRef.current;
    if (!searchPort || !expected) return;
    void searchPort.cancelRebuild({ expectedSessionId: expected }).then((value) => {
      if (activeSessionIdRef.current === expected) setIndexStatus(value);
    }, () => undefined);
  }, [activeSessionIdRef, searchPort]);

  const openSearchFolder = useCallback((hit: { id: string; name?: string; kind: "file" | "folder"; parentId: string | null }) => {
    const targetFolderId = hit.kind === "folder" ? hit.id : hit.parentId;
    if (!targetFolderId) {
      onOpenFolder(null);
      onNavigate("files");
      return;
    }
    // R59-E N1: the hit's own name lets a mirror-miss folder still navigate
    // immediately; the full path is patched in when the network answer lands.
    onOpenFolder(targetFolderId, hit.kind === "folder" ? hit.name ?? null : null);
  }, [onNavigate, onOpenFolder]);

  const closeExternalShare = useCallback(() => {
    setExternalShare(null);
    onNavigate(externalReturnPage);
  }, [externalReturnPage, onNavigate]);

  const openShareCode = useCallback((origin: HTMLElement) => {
    setOverlayOpen(false);
    setShareCodeDialog({ origin });
  }, []);

  const acceptShareCode = useCallback((code: string, passcode: string | null) => {
    setShareCodeDialog(null);
    searchQueryToken.current += 1;
    setExternalReturnPage(activePage === "external" ? "files" : activePage as SearchNavigationTarget);
    setExternalShare({ code, passcode, token: searchQueryToken.current });
    onNavigate("external");
  }, [activePage, onNavigate]);

  return {
    acceptShareCode, changeSearchFilter, changeSearchSort, clearSearchDraft, clearSearchForSidebarNavigation, closeExternalShare,
    externalShare, indexStatus, openShareCode, openSearchFolder, overlayOpen,
    refreshHistory, refreshIndexStatus, runSearchCancelRebuild, runSearchHistoryClear,
    runSearchHistoryRemove, runSearchRebuild, searchDraft, searchFieldRef, searchFilter,
    searchHistory, searchQuery, searchSort, searchViewMode, setOverlayOpen, setSearchDraft,
    setSearchViewMode, shareCodeDialog, setShareCodeDialog, submitSearch,
  };
}
