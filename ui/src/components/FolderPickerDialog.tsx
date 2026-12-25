import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { FieldShell } from "./FieldShell";
import { Icon } from "./Icon";
import { InlineNotice } from "./InlineNotice";
import { Input } from "./Input";
import { ListItem } from "./ListItem";
import { useCursorPagination } from "./useCursorPagination";
import type { ImportBrowserOptions } from "./import/useImportBrowser";

export const FOLDER_PICKER_SEARCH_DELAY_MS = 120;

export interface PickerFolder {
  id: string;
  name: string;
  /** Full display path for the row tooltip (search results carry one). */
  path?: string;
  /** LC-6: ids of the folders above this one, as far as the local index knows them (search results). */
  ancestorIds?: readonly string[];
}

export interface FolderPickerLabels {
  title: string;
  rootLabel: string;
  backLabel: string;
  currentLocationLabel: (name: string) => string;
  loadingLabel: string;
  emptyLabel: string;
  /** Second line under `emptyLabel`, for a folder that can be the target. */
  emptyHint: string;
  retryLabel: string;
  reloadLabel: string;
  confirmLabel: string;
  cancelLabel: string;
  searchPlaceholder?: string;
  searchLabel?: string;
  searchEmptyLabel?: string;
  blockedTargetLabel?: string;
}

/** FB-22: local folder search supplied once at App level (0 HTTP). */
export interface FolderPickerContextLabels {
  searchPlaceholder: string;
  searchLabel: string;
  searchEmptyLabel: string;
  blockedTargetLabel: string;
}

export interface FolderPickerContextValue {
  labels: FolderPickerContextLabels;
  searchFolderPage?: ImportBrowserOptions["searchDrive"];
  searchFolders?(input: { keyword: string; expectedSessionId: string }): Promise<PickerFolder[]>;
}

export const FolderPickerContext = createContext<FolderPickerContextValue | null>(null);

export interface FolderPickerDialogProps {
  open: boolean;
  mode: "move" | "copy";
  sourceIds: readonly string[];
  /** FB-23: the sources' current parent; targets equal to it are blocked. */
  sourceParentId?: string | null;
  allowRoot?: boolean;
  sessionId: string;
  labels: FolderPickerLabels;
  /** LNK-3: the popup picker fills its window edge to edge without the search box. */
  variant?: "dialog" | "sheet";
  listFolders(input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }): Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  resolveError?: (error: unknown) => { retry: "none" | "manual" | "reconcile" } | null;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  onClose: () => void;
  onConfirm: (target: { id: string | null; name: string }) => void;
}

/**
 * Shared target picker (161/162). Reuses the drive_list_folders pagination with
 * FE-D10 single-flight load more, explicit retry, duplicate-cursor stop and silent last page.
 * FB-23 (2026-12-19): move and copy share one target block rule — the source parent and
 * selected-folder subtrees are blocked with the official message.
 */
export function FolderPickerDialog({
  open,
  sourceIds,
  sourceParentId,
  allowRoot = true,
  sessionId,
  labels,
  variant = "dialog",
  listFolders,
  resolveError,
  originElement,
  onClose,
  onConfirm,
}: FolderPickerDialogProps) {
  const [path, setPath] = useState<{ id: string | null; name: string }[]>([
    { id: null, name: labels.rootLabel },
  ]);
  const [folders, setFolders] = useState<PickerFolder[]>([]);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [selected, setSelected] = useState<{ id: string | null; name: string } | null>(null);
  const [requestEpoch, setRequestEpoch] = useState(0);
  const [searchText, setSearchText] = useState("");
  const [searchResults, setSearchResults] = useState<PickerFolder[] | null>(null);
  const [searchState, setSearchState] = useState<"idle" | "loading" | "ready" | "error">("idle");
  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const lastExecutedRef = useRef<string | null>(null);
  const focusFirstRowRef = useRef(false);
  const pickerContext = useContext(FolderPickerContext);
  const searchApi = pickerContext?.searchFolders;

  const current = path.at(-1) ?? { id: null, name: labels.rootLabel };
  const scopeKey = `${open ? 1 : 0}|${sessionId}|${current.id ?? ""}|${requestEpoch}`;
  const {
    nextCursor,
    appendStatus,
    runFirst,
    loadMore: loadMorePage,
    reset: resetPagination,
    invalidate,
  } = useCursorPagination({ scopeKey });

  // FX-PICK-1: a remount with the same scope (StrictMode, keep-alive) must re-run the first page,
  // because the cleanup invalidated the in-flight one.
  useEffect(() => () => { invalidate(); lastExecutedRef.current = null; }, [invalidate]);

  useEffect(() => {
    if (open) return;
    lastExecutedRef.current = null;
    focusFirstRowRef.current = false;
    setPath([{ id: null, name: labels.rootLabel }]);
    setFolders([]);
    setSelected(null);
    setStatus("loading");
    setSearchText("");
    setSearchResults(null);
    setSearchState("idle");
    resetPagination();
    setRequestEpoch((n) => n + 1);
  }, [open, labels.rootLabel, resetPagination]);

  useEffect(() => {
    if (!open || lastExecutedRef.current === scopeKey) {
      return;
    }
    lastExecutedRef.current = scopeKey;
    void runFirst(
      () => listFolders({ parentId: current.id, expectedSessionId: sessionId }),
      {
        onPage: (page) => {
          setFolders(page.items);
          setStatus("ready");
        },
        onError: () => {
          setStatus("error");
        },
      },
    );
  }, [scopeKey, open, current.id, sessionId, listFolders, runFirst]);

  const keyword = searchText.trim();
  const searching = keyword.length > 0;
  useEffect(() => {
    if (!open || keyword.length === 0) {
      setSearchResults(null);
      setSearchState("idle");
      return;
    }
    if (!searchApi) {
      setSearchResults([]);
      setSearchState("ready");
      return;
    }
    let cancelled = false;
    setSearchState("loading");
    const timer = setTimeout(() => {
      void searchApi({ keyword, expectedSessionId: sessionId })
        .then(
          (items) => {
            if (cancelled) return;
            setSearchResults(items);
            setSearchState("ready");
          },
          () => {
            if (cancelled) return;
            setSearchResults([]);
            setSearchState("error");
          },
        );
    }, FOLDER_PICKER_SEARCH_DELAY_MS);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [open, keyword, searchApi, sessionId]);

  const loadMore = useCallback(() => {
    void loadMorePage(
      (cursor) => listFolders({ parentId: current.id, cursor, expectedSessionId: sessionId }),
      {
        classifyError: (error) => (resolveError?.(error)?.retry === "none" ? "stop" : "error"),
        onPage: (page) => {
          setFolders((prev) => {
            const known = new Set(prev.map((folder) => folder.id));
            return [...prev, ...page.items.filter((folder) => !known.has(folder.id))];
          });
        },
      },
    );
  }, [current.id, listFolders, loadMorePage, resolveError, sessionId]);

  useEffect(() => {
    if (appendStatus !== "idle" || nextCursor === null) {
      return;
    }
    const scroll = listRef.current;
    const sentinel = sentinelRef.current;
    if (!scroll || !sentinel) {
      return;
    }
    const check = () => {
      if (
        scroll.clientHeight > 0 &&
        sentinel.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <=
          scroll.clientHeight
      ) {
        loadMore();
      }
    };
    check();
    scroll.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    resize?.observe(scroll);
    return () => {
      scroll.removeEventListener("scroll", check);
      resize?.disconnect();
    };
  }, [appendStatus, nextCursor, loadMore]);

  // The list box holds the focus while the folder is read, so a second Enter meets neither the
  // confirming button nor the panel; then the first row takes it.
  const holdFocusForRows = () => {
    focusFirstRowRef.current = true;
    listRef.current?.focus({ preventScroll: true });
  };
  useLayoutEffect(() => {
    if (status !== "ready" || !focusFirstRowRef.current) return;
    focusFirstRowRef.current = false;
    const list = listRef.current;
    // Only from the list box or from around it: the user may have moved on to another control.
    if (!list || !document.activeElement?.contains(list)) return;
    (list.querySelector<HTMLElement>('[role="option"]:not([aria-disabled="true"])') ?? list).focus();
  }, [status]);

  const drillInto = (folder: PickerFolder) => {
    holdFocusForRows();
    setPath((prev) => [...prev, { id: folder.id, name: folder.name }]);
    setFolders([]);
    setSelected(null);
    setStatus("loading");
    resetPagination();
    setRequestEpoch((n) => n + 1);
  };

  const goBack = () => {
    holdFocusForRows();
    setPath((prev) => (prev.length > 1 ? prev.slice(0, -1) : prev));
    setFolders([]);
    setSelected(null);
    setStatus("loading");
    resetPagination();
    setRequestEpoch((n) => n + 1);
  };

  const reload = () => {
    setStatus("loading");
    resetPagination();
    setRequestEpoch((n) => n + 1);
  };

  const sourceSet = useMemo(() => new Set(sourceIds), [sourceIds]);
  // LC-6: a source, or a folder below one, decided by ids because names repeat. Browsed rows need
  // no ancestors: a source row cannot be entered.
  const isInSource = (folder: PickerFolder) =>
    sourceSet.has(folder.id) || Boolean(folder.ancestorIds?.some((id) => sourceSet.has(id)));
  // LC-53: during a search only a chosen hit is a target; the open folder is out of sight.
  const noHitChosen = searching && selected === null;
  const effectiveTarget = selected ?? current;
  const targetId = effectiveTarget.id;
  const isSourceParent =
    sourceParentId !== undefined && (targetId ?? null) === sourceParentId;
  const targetIsSource = targetId !== null && sourceSet.has(targetId);
  const breadcrumbBlocked = path.some(
    (crumb) => crumb.id !== null && sourceSet.has(crumb.id),
  );
  const blocked = !noHitChosen && (isSourceParent || targetIsSource || breadcrumbBlocked);
  const rootBlocked = targetId === null && !allowRoot;
  // Nobody confirms a folder whose content was not shown yet; a chosen search hit was shown.
  const targetShown = searching ? selected !== null : status === "ready";
  const confirmDisabled = blocked || rootBlocked || !targetShown;
  const blockedLabel = labels.blockedTargetLabel ?? pickerContext?.labels.blockedTargetLabel ?? "";
  const searchPlaceholder = labels.searchPlaceholder ?? pickerContext?.labels.searchPlaceholder ?? "";
  const searchLabel = labels.searchLabel ?? searchPlaceholder;
  const searchEmptyLabel = labels.searchEmptyLabel ?? pickerContext?.labels.searchEmptyLabel ?? "";
  const fullPathOf = (folder: PickerFolder) =>
    folder.path ?? [...path.map((crumb) => crumb.name), folder.name].join(" / ");

  return (
    <Dialog
      open={open}
      labelledBy="folder-picker-title"
      className={`mp-folder-picker${variant === "sheet" ? " mp-folder-picker--sheet" : ""}`}
      originElement={originElement}
      onClose={onClose}
    >
      <header className="mp-dialog-header">
        <button
          type="button"
          className="mp-dialog-back mp-press"
          aria-label={labels.backLabel}
          disabled={path.length <= 1}
          onClick={goBack}
        >
          <Icon name="chevron-left" size={18} />
        </button>
        <h2 id="folder-picker-title">{labels.title}</h2>
        <span className="mp-dialog-location mp-text-truncate" title={labels.currentLocationLabel(current.name)}>{labels.currentLocationLabel(current.name)}</span>
      </header>
      {searchApi ? (
        <div className="mp-picker-search">
          <FieldShell variant="boxed">
            <Icon name="search" size={16} className="mp-picker-search-icon" />
            <Input
              variant="embedded"
              className="mp-picker-search-input"
              aria-label={searchLabel}
              placeholder={searchPlaceholder}
              value={searchText}
              autoComplete="off"
              enterKeyHint="search"
              spellCheck={false}
              onChange={(event) => {
                setSearchText(event.currentTarget.value);
                // Another text shows other rows, so the earlier choice would be out of sight.
                setSelected(null);
              }}
            />
          </FieldShell>
        </div>
      ) : null}
      <div ref={listRef} className="mp-picker-list" role="listbox" tabIndex={-1} data-focus-sink aria-label={labels.title}>
        {searching ? (
          searchState === "loading" || searchState === "idle" ? (
            <p className="mp-picker-status">{labels.loadingLabel}</p>
          ) : searchState === "error" ? (
            <p className="mp-picker-status">{searchEmptyLabel}</p>
          ) : searchResults && searchResults.length > 0 ? (
            searchResults.map((folder) => {
              const blockedRow = isInSource(folder);
              return (
                <div key={folder.id} className="mp-picker-row" title={fullPathOf(folder)}>
                  <ListItem
                    label={folder.name}
                    description={blockedRow ? blockedLabel : undefined}
                    disabled={blockedRow}
                    selected={selected?.id === folder.id}
                    onClick={() => setSelected({ id: folder.id, name: folder.name })}
                    onOpen={() => setSelected({ id: folder.id, name: folder.name })}
                    trailing={<Icon name="folder" size={16} />}
                  />
                </div>
              );
            })
          ) : (
            <p className="mp-picker-status">{searchEmptyLabel}</p>
          )
        ) : (
          <>
            {allowRoot && path.length <= 1 ? (
              <ListItem
                label={labels.rootLabel}
                selected={selected?.id === null}
                onClick={() => setSelected({ id: null, name: labels.rootLabel })}
              />
            ) : null}
            {status === "loading" ? (
              <p className="mp-picker-status">{labels.loadingLabel}</p>
            ) : status === "error" ? (
              <p className="mp-picker-status">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => {
                    setStatus("loading");
                    setRequestEpoch((n) => n + 1);
                  }}
                >
                  {labels.retryLabel}
                </Button>
              </p>
            ) : (
              folders.map((folder, index) => {
                const rowBlocked = isInSource(folder);
                return (
                  <div key={folder.id} className="mp-picker-row" title={fullPathOf(folder)}>
                    <ListItem
                      label={folder.name}
                      disabled={rowBlocked}
                      selected={selected?.id === folder.id}
                      onFocus={() => {
                        if (index >= folders.length - 4 && appendStatus === "idle") loadMore();
                      }}
                      trailing={
                        <button
                          type="button"
                          className="mp-list-item-chevron mp-press"
                          aria-label={folder.name}
                          disabled={rowBlocked}
                          onClick={(event) => {
                            event.stopPropagation();
                            if (!rowBlocked) drillInto(folder);
                          }}
                        >
                          <Icon name="chevron-right" size={16} />
                        </button>
                      }
                      onClick={() => setSelected({ id: folder.id, name: folder.name })}
                      onOpen={() => {
                        if (!rowBlocked) drillInto(folder);
                      }}
                    />
                  </div>
                );
              })
            )}
            {status === "ready" && folders.length === 0 && nextCursor === null && (path.length > 1 || !allowRoot) ? (
              <p className="mp-picker-status mp-picker-status--lines">
                <span>{labels.emptyLabel}</span>
                {blocked || rootBlocked ? null : <span>{labels.emptyHint}</span>}
              </p>
            ) : null}
            {appendStatus === "loading" ? <p className="mp-picker-status">{labels.loadingLabel}</p> : null}
            {appendStatus === "error" ? (
              <p className="mp-picker-status">
                <Button variant="secondary" size="sm" onClick={loadMore}>
                  {labels.retryLabel}
                </Button>
              </p>
            ) : null}
            {appendStatus === "stopped" ? (
              <p className="mp-picker-status">
                <Button variant="secondary" size="sm" onClick={reload}>
                  {labels.reloadLabel}
                </Button>
              </p>
            ) : null}
            <div ref={sentinelRef} aria-hidden="true" />
          </>
        )}
      </div>
      {blocked ? (
        <div className="mp-picker-notice">
          <InlineNotice tone="error" fullWidth message={blockedLabel} />
        </div>
      ) : null}
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel>{labels.cancelLabel}</Button>
        <Button
          data-dialog-confirm
          variant="primary"
          disabled={confirmDisabled}
          onClick={() => {
            if (!confirmDisabled) onConfirm({ id: targetId, name: effectiveTarget.name });
          }}
        >
          {labels.confirmLabel}
        </Button>
      </footer>
    </Dialog>
  );
}
