import { useCallback, useEffect, useRef, type ComponentProps, type KeyboardEvent, type MouseEvent } from "react";
import type { CollectionEntry } from "./FileCard";

export interface FileEntryCommonProps {
  entry: CollectionEntry;
  selected: boolean;
  starredLabel: string;
  selectItemLabel?: (name: string) => string;
  pinnedLabel?: string;
  thumbnailUrl?: string | null;
  onThumbnailError?: (entryId: string, url: string) => void;
  onThumbnailLoad?: (entryId: string) => void;
  ariaPosInSet?: number;
  ariaSetSize?: number;
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  onOpen: (entry: CollectionEntry) => void;
  onArrowNav: (currentId: string, direction: "next" | "prev", extendRange?: boolean) => void;
  itemRef?: (el: HTMLElement | null) => void;
  /** UI-36(c): the single roving Tab stop of the list; nested buttons follow it. */
  tabStop?: boolean;
  restoring?: boolean;
  onItemDragStart?: (event: React.DragEvent<HTMLDivElement>, entryId: string) => void;
  collectionMembership?: { count: number; tooltip: string };
}

/** UI-36(c): one roving Tab stop per entry; its nested buttons follow the active entry. */
export function useFileEntryTabStop(tabStop: boolean, itemRef?: (el: HTMLElement | null) => void) {
  const rootRef = useRef<HTMLDivElement>(null);
  const setRootRef = useCallback((element: HTMLDivElement | null) => {
    rootRef.current = element;
    itemRef?.(element);
  }, [itemRef]);
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    for (const node of root.querySelectorAll<HTMLElement>('button, a[href], input, select, textarea, [tabindex]')) {
      node.tabIndex = tabStop ? 0 : -1;
    }
  });
  return { setRootRef };
}

export function fileEntryClickHandler(
  entryId: string,
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void,
) {
  return (event: MouseEvent<HTMLDivElement>) => {
    onSelect(entryId, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey });
  };
}

// reuse-ignore: shared entry key handling for FileCard/FileRow (UI-36(c); TaskRow keeps its own ARIA row key contract)
export function fileEntryKeyDownHandler(
  entry: CollectionEntry,
  handlers: Pick<FileEntryCommonProps, "onSelect" | "onOpen" | "onArrowNav">,
  options: { horizontal: boolean; selfTargetOnly: boolean },
) {
  return (event: KeyboardEvent<HTMLDivElement>) => {
    if (options.selfTargetOnly && event.target !== event.currentTarget) return;
    if (event.key === " ") {
      event.preventDefault();
      handlers.onSelect(entry.id, { additive: true, range: false });
    } else if (event.key === "Enter") {
      event.preventDefault();
      handlers.onOpen(entry);
    } else if (event.key === "ArrowDown" || (options.horizontal && event.key === "ArrowRight")) {
      event.preventDefault();
      handlers.onArrowNav(entry.id, "next", event.shiftKey);
    } else if (event.key === "ArrowUp" || (options.horizontal && event.key === "ArrowLeft" && !event.altKey)) { // KBD-4: Alt+← goes one folder up
      event.preventDefault();
      handlers.onArrowNav(entry.id, "prev", event.shiftKey);
    }
  };
}

// reuse-ignore: option DOM attributes shared by FileCard/FileRow (UI-36(c) entry point)
export function fileEntryOptionProps({
  entry,
  selected,
  ariaPosInSet,
  ariaSetSize,
  tabStop,
  restoring,
  className,
  onItemDragStart,
  setRootRef,
  onClick,
  onDoubleClick,
  onKeyDown,
}: {
  entry: CollectionEntry;
  selected: boolean;
  ariaPosInSet?: number;
  ariaSetSize?: number;
  tabStop: boolean;
  restoring?: boolean;
  className: string;
  onItemDragStart?: (event: React.DragEvent<HTMLDivElement>, entryId: string) => void;
  setRootRef: (element: HTMLDivElement | null) => void;
  onClick: (event: MouseEvent<HTMLDivElement>) => void;
  onDoubleClick: () => void;
  onKeyDown: (event: KeyboardEvent<HTMLDivElement>) => void;
}): ComponentProps<"div"> & { "data-entry-id": string; "data-restoring"?: string; "data-pending"?: string } {
  return {
    ref: setRootRef,
    tabIndex: tabStop ? 0 : -1,
    "aria-selected": selected,
    "aria-posinset": ariaPosInSet,
    "aria-setsize": ariaSetSize,
    "data-entry-id": entry.id,
    "data-restoring": restoring ? "true" : undefined,
    "data-pending": entry.pending ? "true" : undefined,
    className,
    draggable: onItemDragStart ? true : undefined,
    onDragStart: onItemDragStart ? (event) => onItemDragStart(event, entry.id) : undefined,
    onClick,
    onMouseDown: (event) => { if (event.shiftKey) event.preventDefault(); },
    onDoubleClick,
    onKeyDown,
  };
}
