import { useCallback, useLayoutEffect, useRef, type SyntheticEvent } from "react";
import type { LibraryEntity, LibraryEntityKind, LibraryEntityRef } from "../../../domain/library";
import type { LibrarySegment } from "./useLibraryPrefs";

interface Options {
  accountKey: string;
  segment: LibrarySegment;
  selectedWork: string | null;
  entityKey: string | null;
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
  changeSegment,
  openWork,
  openEntity,
  openEntityRef,
  openTag,
  loadMore,
}: Options) {
  // FB-08: per-account, per-tab scroll memory (wall list only; work/entity pages
  // keep it untouched).
  const panelRef = useRef<HTMLElement>(null);
  const scrollByTab = useRef<Map<string, number>>(new Map());
  const tabKey = `${accountKey}:${segment}`;
  const saveTabScroll = useCallback(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey) return;
    scrollByTab.current.set(tabKey, panel.scrollTop);
  }, [entityKey, selectedWork, tabKey]);
  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!panel || selectedWork || entityKey) return;
    panel.scrollTop = scrollByTab.current.get(tabKey) ?? 0;
  }, [entityKey, selectedWork, tabKey]);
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
    if (!selectedWork && !entityKey) scrollByTab.current.set(tabKey, event.currentTarget.scrollTop);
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
