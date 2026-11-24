import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { ListItem } from "./ListItem";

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

type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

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
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [seenCursors, setSeenCursors] = useState<string[]>([]);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [appendStatus, setAppendStatus] = useState<AppendStatus>("idle");
  const [selected, setSelected] = useState<{ id: string | null; name: string } | null>(null);
  const [requestEpoch, setRequestEpoch] = useState(0);
  const inFlightRef = useRef<string | null>(null);
  const mountedRef = useRef(true);
  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const lastExecutedRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (open) return;
    lastExecutedRef.current = null;
    setPath([{ id: null, name: labels.rootLabel }]);
    setFolders([]);
    setNextCursor(null);
    setSeenCursors([]);
    setSelected(null);
    setAppendStatus("idle");
    setStatus("loading");
    setRequestEpoch((n) => n + 1);
  }, [open, labels.rootLabel]);

  const current = path.at(-1) ?? { id: null, name: labels.rootLabel };
  const scopeKey = `${open ? 1 : 0}|${sessionId}|${current.id ?? ""}|${requestEpoch}`;
  const activeScope = useRef(scopeKey);
  activeScope.current = scopeKey;

  useEffect(() => {
    if (!open || lastExecutedRef.current === scopeKey) {
      return;
    }
    lastExecutedRef.current = scopeKey;
    inFlightRef.current = scopeKey;
    listFolders({ parentId: current.id, expectedSessionId: sessionId })
      .then(
        (page) => {
          if (!mountedRef.current || activeScope.current !== scopeKey) return;
          setFolders(page.items);
          setNextCursor(page.nextCursor);
          setSeenCursors([]);
          setStatus("ready");
          setAppendStatus(page.nextCursor === null ? "exhausted" : "idle");
        },
        () => {
          if (!mountedRef.current || activeScope.current !== scopeKey) return;
          setStatus("error");
          setAppendStatus("idle");
        },
      )
      .finally(() => {
        if (inFlightRef.current === scopeKey) inFlightRef.current = null;
      });
  }, [scopeKey, open, current.id, sessionId, listFolders]);

  const loadMore = useCallback(() => {
    if (inFlightRef.current === scopeKey || nextCursor === null) {
      return;
    }
    const cursor = nextCursor;
    if (seenCursors.includes(cursor)) {
      setNextCursor(null);
      setAppendStatus("stopped");
      return;
    }
    inFlightRef.current = scopeKey;
    setAppendStatus("loading");
    listFolders({ parentId: current.id, cursor, expectedSessionId: sessionId })
      .then(
        (page) => {
          if (!mountedRef.current || activeScope.current !== scopeKey) return;
          const seen = [...seenCursors, cursor];
          const known = new Set(folders.map((folder) => folder.id));
          const merged = [...folders, ...page.items.filter((folder) => !known.has(folder.id))];
          setFolders(merged);
          setSeenCursors(seen);
          if (page.nextCursor !== null && seen.includes(page.nextCursor)) {
            setNextCursor(null);
            setAppendStatus("stopped");
          } else {
            setNextCursor(page.nextCursor);
            setAppendStatus(page.nextCursor === null ? "exhausted" : "idle");
          }
        },
        (error: unknown) => {
          if (!mountedRef.current || activeScope.current !== scopeKey) return;
          const parsed = resolveError?.(error);
          if (parsed?.retry === "none") {
            setNextCursor(null);
            setAppendStatus("stopped");
          } else {
            setAppendStatus("error");
          }
        },
      )
      .finally(() => {
        if (inFlightRef.current === scopeKey) inFlightRef.current = null;
      });
  }, [current.id, folders, listFolders, nextCursor, resolveError, scopeKey, seenCursors, sessionId]);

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
    setNextCursor(null);
    setSeenCursors([]);
    setSelected(null);
    setAppendStatus("idle");
    setStatus("loading");
    setRequestEpoch((n) => n + 1);
  };

  const goBack = () => {
    setPath((prev) => (prev.length > 1 ? prev.slice(0, -1) : prev));
    setFolders([]);
    setNextCursor(null);
    setSeenCursors([]);
    setSelected(null);
    setAppendStatus("idle");
    setStatus("loading");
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
        <span className="mp-dialog-location">{labels.currentLocationLabel(current.name)}</span>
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
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                setNextCursor(null);
                setSeenCursors([]);
                setAppendStatus("idle");
                setStatus("loading");
                setRequestEpoch((n) => n + 1);
              }}
            >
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
