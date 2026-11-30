import { useCallback, type PointerEvent } from "react";
import {
  beginTrashLoadMore,
  beginTrashRefresh,
  beginTrashRetryInitial,
  selectTrashEntry,
  setTrashViewMode,
  toggleSelectAllTrash,
} from "../state/reducer";
import type { TrashState } from "../state/types";

export interface TrashListControlsArgs {
  updateTrash: (updater: (prev: TrashState) => TrashState) => void;
}

/** List, selection and view-mode handlers (moved verbatim from TrashPage.tsx). */
export function useTrashListControls({ updateTrash }: TrashListControlsArgs) {
  const handleRetryInitial = useCallback(() => {
    updateTrash(beginTrashRetryInitial);
  }, [updateTrash]);

  const handleRefresh = useCallback(() => {
    updateTrash(beginTrashRefresh);
  }, [updateTrash]);

  const handleLoadMore = useCallback(() => {
    updateTrash((prev) => beginTrashLoadMore(prev));
  }, [updateTrash]);

  const handleSelectEntry = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    updateTrash((prev) => selectTrashEntry(prev, entryId, modifiers));
  }, [updateTrash]);

  const handleToggleSelectAll = useCallback(() => {
    updateTrash(toggleSelectAllTrash);
  }, [updateTrash]);

  const handleChangeViewMode = useCallback((viewMode: "grid" | "list") => {
    updateTrash((prev) => setTrashViewMode(prev, viewMode));
  }, [updateTrash]);

  const handleViewSwitchPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    event.currentTarget.style.setProperty("--mx", `${event.clientX - rect.left}px`);
    event.currentTarget.style.setProperty("--my", `${event.clientY - rect.top}px`);
  };

  return {
    handleRetryInitial,
    handleRefresh,
    handleLoadMore,
    handleSelectEntry,
    handleToggleSelectAll,
    handleChangeViewMode,
    handleViewSwitchPointerMove,
  };
}
