import { useCallback, useLayoutEffect, useRef, type SyntheticEvent } from "react";
import type { LibraryEntity, LibraryEntityKind, LibraryEntityRef } from "../../../domain/library";
import type { LibrarySegment } from "./useLibraryPrefs";

interface Options {
  accountKey: string;
  segment: LibrarySegment;
  selectedWork: string | null;
  entityKey: string | null;
  /** V12/F4: the rows of this tab are not on the wall yet. It paints those of the place before, the loading
   *  state or an error, and where the panel stands then is not a position of this tab. */
  rowsHeld?: boolean;
  /** F2: the place goes back to a work. The wall brings it to its place, and a second scroll from here
   *  would look like one of the user, which ends its search in the later pages. */
  anchored?: boolean;
  changeSegment: (segment: LibrarySegment) => void;
  openWork: (folderId: string) => void;
  openEntity: (value: LibraryEntity) => void;
  openEntityRef: (kind: LibraryEntityKind, ref: LibraryEntityRef) => void;
  openTag: (tag: { entityId: number; name: string; avatarEntryId?: string | null }) => void;
  loadMore: () => Promise<void> | void;
}

export function useLibraryTabScroll({
  accountKey,
  segment,
  selectedWork,
  entityKey,
  rowsHeld = false,
  anchored = false,
  changeSegment,
  openWork,
  openEntity,
  openEntityRef,
  openTag,
  loadMore,
}: Options) {
  // FB-08: per-account, per-tab scroll memory (wall list only; work/entity pages
  // keep it untouched).
  const panelRef = useRef<HTMLDivElement>(null);
  const scrollByTab = useRef<Map<string, number>>(new Map());
  const tabKey = `${accountKey}:${segment}`;
  const saveTabScroll = useCallback(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey || rowsHeld) return;
    scrollByTab.current.set(tabKey, panel.scrollTop);
  }, [entityKey, rowsHeld, selectedWork, tabKey]);
  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey || rowsHeld || anchored) return;
    panel.scrollTop = scrollByTab.current.get(tabKey) ?? 0;
  }, [anchored, entityKey, rowsHeld, selectedWork, tabKey]);
  const resetQueryScroll = () => {
    const panel = panelRef.current;
    if (!panel) return;
    panel.scrollTop = 0;
    panel.dataset.scrolled = "false";
    if (!selectedWork && !entityKey) scrollByTab.current.set(tabKey, 0);
  };
  const changeTab = useCallback((next: LibrarySegment) => {
    saveTabScroll();
    changeSegment(next);
  }, [changeSegment, saveTabScroll]);
  const openWorkWithSave = useCallback((folderId: string) => {
    saveTabScroll();
    openWork(folderId);
  }, [openWork, saveTabScroll]);
  const openEntityWithSave = useCallback((value: LibraryEntity) => {
    saveTabScroll();
    openEntity(value);
  }, [openEntity, saveTabScroll]);
  const openEntityRefWithSave = useCallback((kind: LibraryEntityKind, ref: LibraryEntityRef) => {
    saveTabScroll();
    openEntityRef(kind, ref);
  }, [openEntityRef, saveTabScroll]);
  const openTagWithSave = useCallback((tag: { entityId: number; name: string; avatarEntryId?: string | null }) => {
    saveTabScroll();
    openTag(tag);
  }, [openTag, saveTabScroll]);
  const onScroll = (event: SyntheticEvent<HTMLElement>) => {
    event.currentTarget.dataset.scrolled = String(event.currentTarget.scrollTop > 2);
    if (!selectedWork && !entityKey && !rowsHeld) scrollByTab.current.set(tabKey, event.currentTarget.scrollTop);
    if (segment !== "works" && segment !== "collections" &&
        event.currentTarget.scrollHeight - event.currentTarget.scrollTop - event.currentTarget.clientHeight < event.currentTarget.clientHeight * 2) {
      void loadMore();
    }
  };
  return {
    panelRef,
    resetQueryScroll,
    changeTab,
    openWorkWithSave,
    openEntityWithSave,
    openEntityRefWithSave,
    openTagWithSave,
    onScroll,
  };
}
