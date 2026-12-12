import { useEffect, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { CollectionEntry } from "../../../components";
import { canOpenMediaEntry, hasWriteCapabilities, type DriveEntry, type DrivePort } from "../../files";
import { selectSearchHit } from "../state/reducer";
import type { SearchPageState } from "../state/types";

/** COL-R09: the opened entry is fenced by session + search epoch + page activity,
 * so a new query/filter, a session switch or leaving the results page closes it. */
export interface SearchContextMenuTarget {
  entryId: string;
  anchor: HTMLElement;
  x: number;
  y: number;
  epoch: number;
  sessionId: string;
}

export interface UseSearchContextMenuOptions {
  sessionId: string;
  epoch: number;
  active: boolean;
  drivePort: DrivePort;
  stateRef: MutableRefObject<SearchPageState>;
  setState: Dispatch<SetStateAction<SearchPageState>>;
  onAddToCollections?: (entryIds: string[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  moveToTrash?: unknown;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  /** CONS-R11 (SEL-A04): pins count as a write capability, like FilesPage.tsx:314. */
  localPins?: unknown;
}

export function useSearchContextMenu(o: UseSearchContextMenuOptions) {
  const [context, setContext] = useState<SearchContextMenuTarget | null>(null);
  // SRC-B03 mirrors the Files gating: a read-only port only menus single (or zero) selections.
  const hasWritePort = hasWriteCapabilities(o.drivePort, o.moveToTrash, o.onShare)
    || Boolean(o.onAddToCollections)
    || Boolean(o.localPins && o.drivePort.pinEntry && o.drivePort.unpinEntry);
  const openContext = context !== null
    && context.sessionId === o.sessionId
    && context.epoch === o.epoch
    && o.active
    ? context
    : null;
  useEffect(() => { setContext(null); }, [o.active, o.epoch, o.sessionId]);
  const handleContext = (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => {
    const current = o.stateRef.current;
    const isSelected = current.selectedIds.includes(entry.id);
    if (!hasWritePort && !o.onDownload && ((isSelected && current.selectedIds.length > 1)
      || (!o.drivePort.getEntry && entry.kind !== "folder" && !canOpenMediaEntry(entry, o.onOpenMedia)))) return;
    // Right click on an already-selected entry preserves the selection; otherwise it becomes sole.
    if (!isSelected) {
      o.setState((prev) => selectSearchHit(prev, entry.id, { additive: false, range: false }));
    }
    setContext({ entryId: entry.id, anchor, x, y, epoch: o.epoch, sessionId: o.sessionId });
  };
  const closeContext = (restoreFocus: boolean) => {
    if (restoreFocus && openContext) openContext.anchor.focus({ preventScroll: true });
    setContext(null);
  };
  return { openContext, handleContext, closeContext, dismissContext: () => setContext(null) };
}
