import { useEffect, useRef, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import {
  createInitialFilesState,
  useBatchOperations,
  useFilesAnnouncements,
  useNameDialog,
  type DriveEntry,
  type DrivePort,
  type DrivePortError,
  type FilesState,
  type TrashUndoResult,
} from "../../files";
import { beginRetryInitial } from "../state/reducer";
import type { NamesTakenLookup } from "../../../domain/namesTaken";
import type { SearchPageState } from "../state/types";

// Sentinel parent so the Files reducers treat the results list as its own scope:
// moves never "stay in the current directory", so succeeded hits are removed (SRC-B03).
const SEARCH_SCOPE_PARENT = "__search_results__";

export interface UseSearchSelectionOptions {
  sessionId: string;
  active?: boolean;
  drivePort: DrivePort;
  state: SearchPageState;
  setState: Dispatch<SetStateAction<SearchPageState>>;
  mountedRef: MutableRefObject<boolean>;
  onSessionChangedRef: MutableRefObject<(error: DrivePortError, expectedSessionId: string) => void>;
  selectedEntries: DriveEntry[];
  allSelectedStarred: boolean;
  moveToTrash?: (input: { entryIds: string[]; expectedSessionId: string; requestId: string }) => Promise<import("../../files").BatchItemResult[]>;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash?: () => Promise<TrashUndoResult>;
  onPublishFeedback?: (
    message: string,
    icon?: "check" | "alert",
    action?: { label: string; onClick: () => void },
  ) => void;
  onOpenFolderById?: (folderId: string | null) => void;
  onContentRevision?: () => void;
  namesTaken?: NamesTakenLookup;
}

/** Runs the Files write dialogs over search hits: same hooks, same ports (SRC-B03).
 * A synthetic FilesState mirror keeps the shared reducers untouched; only items and
 * selection are mapped back, and a mirror reload signal re-issues the search query. */
export function useSearchSelectionActions(o: UseSearchSelectionOptions) {
  const { announcement, announce, showToast, showError } = useFilesAnnouncements({ onPublishFeedback: o.onPublishFeedback });

  const toMirror = (s: SearchPageState): FilesState => ({
    ...createInitialFilesState(s.sessionId),
    sessionId: s.sessionId,
    parentId: SEARCH_SCOPE_PARENT,
    items: s.items,
    pendingOverlay: s.pendingOverlay,
    selectedIds: s.selectedIds,
  });
  const mirrorRef = useRef<FilesState>(toMirror(o.state));
  mirrorRef.current = toMirror(o.state);

  const contentDirty = useRef(false);
  useEffect(() => {
    if (!contentDirty.current) return;
    contentDirty.current = false;
    o.onContentRevision?.();
  }, [o.state, o.onContentRevision]);

  const updateFiles = (updater: (prev: FilesState) => FilesState) => {
    o.setState((prev) => {
      const mirror = toMirror(prev);
      const next = updater(mirror);
      if (next === mirror) return prev;
      if (next.requestEpoch !== mirror.requestEpoch) {
        // Copy into the listed scope / rename reconcile: refresh from the source instead of mapping.
        contentDirty.current = true;
        return beginRetryInitial(prev);
      }
      if (next.items !== mirror.items) contentDirty.current = true;
      const previousById = new Map(prev.items.map((hit) => [hit.id, hit]));
      // Walk the mirror order so a rollback (UX-01) re-inserts an optimistically
      // removed hit at its old index; mirror items are the same runtime hit objects.
      const items: typeof prev.items = [];
      for (const merged of next.items) {
        const hit = previousById.get(merged.id);
        if (!hit) {
          items.push(merged as unknown as (typeof prev.items)[number]);
          continue;
        }
        items.push(merged.name === hit.name && merged.starred === hit.starred
          ? hit
          : { ...hit, name: merged.name, starred: merged.starred });
      }
      return {
        ...prev,
        items,
        selectedIds: next.selectedIds,
        pendingOverlay: next.pendingOverlay as typeof prev.pendingOverlay,
      };
    });
  };

  const batchOps = useBatchOperations({
    sessionId: o.sessionId,
    drivePort: o.drivePort,
    stateRef: mirrorRef,
    mountedRef: o.mountedRef,
    onSessionChangedRef: o.onSessionChangedRef,
    updateFiles,
    selectedEntries: o.selectedEntries,
    allSelectedStarred: o.allSelectedStarred,
    moveToTrash: o.moveToTrash,
    reconcileTrashMutation: o.reconcileTrashMutation,
    onTrashSucceeded: o.onTrashSucceeded,
    onUndoTrash: o.onUndoTrash,
    announce,
    showToast,
    showError,
    navigateToFolder: (targetId) => o.onOpenFolderById?.(targetId),
  });
  const nameDlg = useNameDialog({
    sessionId: o.sessionId,
    active: o.active,
    drivePort: o.drivePort,
    stateRef: mirrorRef,
    mountedRef: o.mountedRef,
    updateFiles,
    announce,
    finishBatch: batchOps.finishBatch,
    handleWriteError: batchOps.handleWriteError,
    namesTaken: o.namesTaken,
  });

  return { announcement, batchOps, nameDlg };
}
