import type { FocusEvent, KeyboardEvent, MouseEvent, MutableRefObject } from "react";
import type { CollectionEntry } from "./FileCard";
import type { CollectionViewMode } from "./ContentHeader";

export type EntryLookup = Map<string, { entry: CollectionEntry; index: number }>;

export function buildEntryLookup(items: readonly CollectionEntry[]): EntryLookup {
  const map: EntryLookup = new Map();
  for (let i = 0; i < items.length; i += 1) {
    map.set(items[i]!.id, { entry: items[i]!, index: i });
  }
  return map;
}

export interface CreateCollectionEventsOptions {
  viewMode: CollectionViewMode;
  itemsRef: MutableRefObject<readonly CollectionEntry[]>;
  entryLookupRef: MutableRefObject<EntryLookup>;
  focusedIdRef: MutableRefObject<string | null>;
  focusEntryByIndex: (targetIndex: number) => void;
  handleArrowNav: (currentId: string, direction: "next" | "prev", extendRange?: boolean) => void;
  stableOnOpen: (entry: CollectionEntry) => void;
  stableOnSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  onTailFocus?: () => void;
  onContext?: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  onBlankContext?: (anchor: HTMLElement, x: number, y: number) => void;
}

export function createCollectionEvents({
  viewMode,
  itemsRef,
  entryLookupRef,
  focusedIdRef,
  focusEntryByIndex,
  handleArrowNav,
  stableOnOpen,
  stableOnSelect,
  onTailFocus,
  onContext,
  onBlankContext,
}: CreateCollectionEventsOptions) {
  return {
    onFocus: (event: FocusEvent<HTMLDivElement>) => {
      const id = (event.target as HTMLElement).dataset.entryId;
      if (!id) return;
      focusedIdRef.current = id;
      const found = entryLookupRef.current.get(id);
      if (found && found.index >= Math.max(0, itemsRef.current.length - 4)) {
        onTailFocus?.();
      }
    },
    onBlur: (event: FocusEvent<HTMLDivElement>) => {
      const nextTarget = event.relatedTarget;
      if (nextTarget instanceof Node && !event.currentTarget.contains(nextTarget)) {
        focusedIdRef.current = null;
      }
    },
    onKeyDown: (event: KeyboardEvent<HTMLDivElement>) => {
      const currentItems = itemsRef.current;
      if (event.key === "End" || event.key === "Home") {
        event.preventDefault();
        if (currentItems.length > 0) {
          focusEntryByIndex(event.key === "End" ? currentItems.length - 1 : 0);
        }
        if (event.key === "End") onTailFocus?.();
      } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
        const anchor = event.target as HTMLElement;
        const entry = entryLookupRef.current.get(anchor.dataset.entryId ?? "")?.entry;
        if (!entry || !onContext) return;
        event.preventDefault();
        const bounds = anchor.getBoundingClientRect();
        onContext(entry, anchor, bounds.left + 8, bounds.top + 8);
      } else if (event.target === event.currentTarget && focusedIdRef.current) {
        const focusedId = focusedIdRef.current;
        const found = entryLookupRef.current.get(focusedId);
        if (!found) return;
        if (event.key === "ArrowDown" || (viewMode === "grid" && event.key === "ArrowRight")) {
          event.preventDefault();
          handleArrowNav(focusedId, "next", event.shiftKey);
        } else if (event.key === "ArrowUp" || (viewMode === "grid" && event.key === "ArrowLeft")) {
          event.preventDefault();
          handleArrowNav(focusedId, "prev", event.shiftKey);
        } else if (event.key === "Enter") {
          event.preventDefault();
          stableOnOpen(found.entry);
        } else if (event.key === " ") {
          event.preventDefault();
          stableOnSelect(focusedId, { additive: true, range: false });
        }
      }
    },
    onContextMenu: (event: MouseEvent<HTMLDivElement>) => {
      const anchor = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]");
      const entry = anchor?.dataset.entryId
        ? entryLookupRef.current.get(anchor.dataset.entryId)?.entry
        : undefined;
      event.preventDefault();
      if (entry && anchor) {
        onContext?.(entry, anchor, event.clientX, event.clientY);
      } else {
        onBlankContext?.(event.currentTarget as HTMLElement, event.clientX, event.clientY);
      }
    },
  };
}
