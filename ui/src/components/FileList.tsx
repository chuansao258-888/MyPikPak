import { useEffect, useRef } from "react";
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
}

export interface FileListProps {
  items: readonly CollectionEntry[];
  selectedIds: readonly string[];
  viewMode: CollectionViewMode;
  labels: FileListLabels;
  onSelect: (entryId: string, additive: boolean) => void;
  onOpen: (entry: CollectionEntry) => void;
}

export function FileList({
  items,
  selectedIds,
  viewMode,
  labels,
  onSelect,
  onOpen,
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

  if (viewMode === "grid") {
    return (
      <div
        ref={containerRef}
        className="mp-file-grid"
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
              metaText={`${primaryMeta}  ·  ${entry.modifiedLabel}`}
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
      <div className="mp-list-header" aria-hidden="true">
        <span>{labels.colName}</span>
        <span className="mp-list-size">{labels.colSize}</span>
        <span>{labels.colModified}</span>
      </div>
      <div
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {items.map((entry) => (
          <FileRow
            key={entry.id}
            entry={entry}
            selected={selectedSet.has(entry.id)}
            onSelect={onSelect}
            onOpen={onOpen}
            onArrowNav={handleArrowNav}
            itemRef={registerRef(entry.id)}
          />
        ))}
      </div>
    </div>
  );
}
