import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { ListItem } from "./ListItem";
import { useCursorPagination } from "./useCursorPagination";

export interface PickerFolder {
  id: string;
  name: string;
}

export interface FolderPickerLabels {
  title: string;
  rootLabel: string;
  backLabel: string;
  currentLocationLabel: (name: string) => string;
  loadingLabel: string;
  emptyLabel: string;
  retryLabel: string;
  reloadLabel: string;
  confirmLabel: string;
  cancelLabel: string;
}

export interface FolderPickerDialogProps {
  open: boolean;
  mode: "move" | "copy";
  sourceIds: readonly string[];
  allowRoot?: boolean;
  sessionId: string;
  labels: FolderPickerLabels;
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
 * move mode disables selected folders and their drilled-in subtrees client-side (Rust re-checks).
 */
export function FolderPickerDialog({
  open,
  mode,
  sourceIds,
  allowRoot = true,
  sessionId,
  labels,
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
  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const lastExecutedRef = useRef<string | null>(null);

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
    setPath([{ id: null, name: labels.rootLabel }]);
    setFolders([]);
    setSelected(null);
    setStatus("loading");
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

  const drillInto = (folder: PickerFolder) => {
    setPath((prev) => [...prev, { id: folder.id, name: folder.name }]);
    setFolders([]);
    setSelected(null);
    setStatus("loading");
    resetPagination();
    setRequestEpoch((n) => n + 1);
  };

  const goBack = () => {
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

  const sourceSet = new Set(sourceIds);
  const subtreeBlocked = mode === "move" && path.some((crumb) => crumb.id !== null && sourceSet.has(crumb.id));
  const confirmBlocked = mode === "move" && selected !== null && selected.id !== null && sourceSet.has(selected.id);

  return (
    <Dialog
      open={open}
      labelledBy="folder-picker-title"
      className="mp-folder-picker"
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
      <div ref={listRef} className="mp-picker-list" role="listbox" aria-label={labels.title}>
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
            const blocked = mode === "move" && sourceSet.has(folder.id);
            return (
              <ListItem
                key={folder.id}
                label={folder.name}
                disabled={blocked}
                selected={selected?.id === folder.id}
                onFocus={() => {
                  if (index >= folders.length - 4 && appendStatus === "idle") loadMore();
                }}
                trailing={
                  <button
                    type="button"
                    className="mp-list-item-chevron mp-press"
                    aria-label={folder.name}
                    disabled={blocked}
                    onClick={(event) => {
                      event.stopPropagation();
                      if (!blocked) drillInto(folder);
                    }}
                  >
                    <Icon name="chevron-right" size={16} />
                  </button>
                }
                onClick={() => setSelected({ id: folder.id, name: folder.name })}
                onOpen={() => {
                  if (!blocked) drillInto(folder);
                }}
              />
            );
          })
        )}
        {status === "ready" && folders.length === 0 && path.length > 1 ? (
          <p className="mp-picker-status">{labels.emptyLabel}</p>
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
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel>{labels.cancelLabel}</Button>
        <Button
          variant="primary"
          disabled={selected === null || subtreeBlocked || confirmBlocked}
          onClick={() => selected && onConfirm(selected)}
        >
          {labels.confirmLabel}
        </Button>
      </footer>
    </Dialog>
  );
}
