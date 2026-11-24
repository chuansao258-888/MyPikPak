import { useEffect, useRef, type ReactNode } from "react";
import { FileCard, type CollectionEntry } from "./FileCard";
import { FileRow } from "./FileRow";
import type { CollectionViewMode } from "./ContentHeader";
import { runInterruptibleAnimation, SPRING_BOUNCY_EASING } from "./motion";

export interface FileListLabels {
  collectionAriaLabel: string;
  colName: string;
  colSize: string;
  colModified: string;
  folderKindLabel: string;
  starredLabel: string;
}

export interface FileListProps {
  items: readonly CollectionEntry[];
  selectedIds: readonly string[];
  viewMode: CollectionViewMode;
  labels: FileListLabels;
  onSelect: (entryId: string, additive: boolean) => void;
  onOpen: (entry: CollectionEntry) => void;
  onTailFocus?: () => void;
  onContext?: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  onBlankContext?: (anchor: HTMLElement, x: number, y: number) => void;
  /** Trailing per-row actions for list view (e.g. trash restore/permanent delete). */
  rowActions?: (entry: CollectionEntry) => ReactNode;
}

export function FileList({
  items,
  selectedIds,
  viewMode,
  labels,
  onSelect,
  onOpen,
  onTailFocus,
  onContext,
  onBlankContext,
  rowActions,
}: FileListProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<Animation | null>(null);
  const prevViewModeRef = useRef<CollectionViewMode>(viewMode);
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());
  const selectedSet = new Set(selectedIds);

  useEffect(() => {
    if (prevViewModeRef.current === viewMode) {
      return;
    }
    prevViewModeRef.current = viewMode;
    runInterruptibleAnimation(
      containerRef.current,
      animRef,
      [
        { opacity: 0.72, transform: "translateY(8px) scale(0.99)" },
        { opacity: 1, transform: "translateY(0) scale(1)" },
      ],
      [{ opacity: 0.78 }, { opacity: 1 }],
      { duration: 320, easing: SPRING_BOUNCY_EASING },
    );
  }, [viewMode]);

  useEffect(() => {
    return () => {
      animRef.current?.cancel();
    };
  }, []);

  const handleArrowNav = (currentId: string, direction: "next" | "prev") => {
    const index = items.findIndex((item) => item.id === currentId);
    if (index === -1 || items.length === 0) {
      return;
    }
    const targetIndex =
      direction === "next"
        ? Math.min(items.length - 1, index + 1)
        : Math.max(0, index - 1);
    const target = items[targetIndex];
    if (target) {
      itemRefs.current.get(target.id)?.focus();
    }
  };

  const registerRef = (id: string) => (el: HTMLElement | null) => {
    if (el) {
      itemRefs.current.set(id, el);
    } else {
      itemRefs.current.delete(id);
    }
  };

  const collectionEvents = {
    onFocus: (event: React.FocusEvent<HTMLDivElement>) => {
      const id = (event.target as HTMLElement).dataset.entryId;
      if (items.slice(-4).some((entry) => entry.id === id)) onTailFocus?.();
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (event.key === "End" || event.key === "Home") {
        event.preventDefault();
        const target = event.key === "End" ? items.at(-1) : items[0];
        if (target) itemRefs.current.get(target.id)?.focus();
        if (event.key === "End") onTailFocus?.();
      } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
        const anchor = event.target as HTMLElement;
        const entry = items.find((item) => item.id === anchor.dataset.entryId);
        if (!entry || !onContext) return;
        event.preventDefault();
        const bounds = anchor.getBoundingClientRect();
        onContext(entry, anchor, bounds.left + 8, bounds.top + 8);
      }
    },
    onContextMenu: (event: React.MouseEvent<HTMLDivElement>) => {
      const anchor = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]");
      const entry = items.find((item) => item.id === anchor?.dataset.entryId);
      event.preventDefault();
      if (entry && anchor) {
        onContext?.(entry, anchor, event.clientX, event.clientY);
      } else {
        onBlankContext?.(event.currentTarget as HTMLElement, event.clientX, event.clientY);
      }
    },
  };

  if (viewMode === "grid") {
    return (
      <div
        ref={containerRef}
        className="mp-file-grid"
        {...collectionEvents}
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {items.map((entry) => {
          const primaryMeta = entry.kind === "folder" ? labels.folderKindLabel : entry.sizeLabel;
          return (
            <FileCard
              key={entry.id}
              entry={entry}
              selected={selectedSet.has(entry.id)}
              metaText={[primaryMeta, entry.modifiedLabel, entry.secondaryLabel].filter(Boolean).join("  ·  ")}
              starredLabel={labels.starredLabel}
              onSelect={onSelect}
              onOpen={onOpen}
              onArrowNav={handleArrowNav}
              itemRef={registerRef(entry.id)}
            />
          );
        })}
      </div>
    );
  }

  return (
    <div ref={containerRef} className="mp-list-panel mp-glass-panel">
      <div className={rowActions ? "mp-list-header mp-list-header--with-actions" : "mp-list-header"} aria-hidden="true">
        <span>{labels.colName}</span>
        <span className="mp-list-size">{labels.colSize}</span>
        <span>{labels.colModified}</span>
        {rowActions ? <span className="mp-list-header-actions" /> : null}
      </div>
      <div
        {...collectionEvents}
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {items.map((entry) => (
          <FileRow
            key={entry.id}
            entry={entry}
            selected={selectedSet.has(entry.id)}
            starredLabel={labels.starredLabel}
            onSelect={onSelect}
            onOpen={onOpen}
            onArrowNav={handleArrowNav}
            itemRef={registerRef(entry.id)}
            actions={rowActions?.(entry)}
          />
        ))}
      </div>
    </div>
  );
}
