import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import {
  Button,
  EmptyState,
  FileList,
  FilesBreadcrumbs,
  FilterChip,
  FilterChips,
  LoadingState,
  type BreadcrumbItem,
  type CollectionEntry,
  type CollectionViewMode,
  type EntryCategory,
} from "../../../components";
import { watchLoadMoreSentinel } from "../../../components/loadMoreSentinel";
import { formatByteSize, formatListTime } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { shares as copy } from "../../../locales/zh-CN/shares";
import { isTextLikeFileName } from "../../../domain/textFiles";
import type { SharedFile } from "../state/types";

export type SharedFilterKind = "all" | "folder" | "file";

function inferCategory(item: SharedFile): EntryCategory {
  if (item.kind === "folder") return "folder";
  if (item.category) return item.category;
  const ext = item.name.split(".").pop()?.toLowerCase() ?? "";
  if (["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "ts"].includes(ext)) return "video";
  if (["jpg", "jpeg", "png", "gif", "webp", "bmp", "svg", "heic", "avif"].includes(ext)) return "image";
  if (["mp3", "flac", "wav", "aac", "ogg", "opus", "m4a"].includes(ext)) return "audio";
  if (["zip", "rar", "7z", "tar", "gz"].includes(ext)) return "archive";
  if (["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "csv", "json"].includes(ext)) return "doc";
  return "other";
}

export function canPreviewSharedFile(item: SharedFile): boolean {
  if (item.kind === "folder") return false;
  const category = inferCategory(item);
  if (category === "image" || category === "video" || category === "audio") return true;
  if (category === "doc" || category === "other") return isTextLikeFileName(item.name);
  return false;
}

function toCollectionEntry(item: SharedFile): CollectionEntry {
  const isFolder = item.kind === "folder";
  return {
    id: item.id,
    name: item.name,
    kind: isFolder ? "folder" : "file",
    category: inferCategory(item),
    sizeLabel: isFolder ? "" : formatByteSize(item.sizeBytes, "file", ""),
    modifiedLabel: item.modifiedAt && Number.isFinite(Date.parse(item.modifiedAt))
      ? formatListTime(Date.parse(item.modifiedAt), Date.now())
      : "",
    modifiedAt: item.modifiedAt ?? null,
    starred: false,
  };
}

export interface SharedFilesProps {
  pageRef?: RefObject<HTMLElement | null>;
  breadcrumbs: readonly BreadcrumbItem[];
  scopeKey: string;
  items: readonly SharedFile[];
  selectedIds: readonly string[];
  viewMode: CollectionViewMode;
  loading: boolean;
  loadingMore: boolean;
  nextCursor: string | null;
  onNavigateBreadcrumb: (segment: BreadcrumbItem) => void;
  onSelectionChange: (ids: string[]) => void;
  onOpenEntry: (entry: SharedFile) => void;
  onLoadMore: () => void;
  onSelectAll: () => void;
}

// reuse-ignore: composes FilesBreadcrumbs, FilterChips and FileList for read-only external share browsing
export function SharedFiles({
  pageRef,
  breadcrumbs,
  scopeKey,
  items,
  selectedIds,
  viewMode,
  loading,
  loadingMore,
  nextCursor,
  onNavigateBreadcrumb,
  onSelectionChange,
  onOpenEntry,
  onLoadMore,
  onSelectAll,
}: SharedFilesProps) {
  const [filter, setFilter] = useState<SharedFilterKind>("all");
  const anchorIdRef = useRef<string | null>(null);
  const tailRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!nextCursor || loadingMore || !pageRef) return;
    return watchLoadMoreSentinel(pageRef.current, tailRef.current, onLoadMore) ?? undefined;
  }, [items, loadingMore, nextCursor, onLoadMore, pageRef, viewMode]);

  const visibleRaw = useMemo(() => {
    if (filter === "folder") return items.filter((item) => item.kind === "folder");
    if (filter === "file") return items.filter((item) => item.kind !== "folder");
    return items;
  }, [filter, items]);

  const entries = useMemo(() => visibleRaw.map(toCollectionEntry), [visibleRaw]);
  const rawById = useMemo(() => new Map(visibleRaw.map((item) => [item.id, item])), [visibleRaw]);

  const handleSelect = (entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    if (modifiers.range && anchorIdRef.current) {
      const ids = visibleRaw.map((item) => item.id);
      const start = ids.indexOf(anchorIdRef.current);
      const end = ids.indexOf(entryId);
      if (start >= 0 && end >= 0) {
        const [from, to] = start < end ? [start, end] : [end, start];
        const rangeIds = ids.slice(from, to + 1);
        onSelectionChange(modifiers.additive ? [...new Set([...selectedIds, ...rangeIds])] : rangeIds);
        return;
      }
    }
    anchorIdRef.current = entryId;
    if (modifiers.additive) {
      onSelectionChange(selectedIds.includes(entryId)
        ? selectedIds.filter((id) => id !== entryId)
        : [...selectedIds, entryId]);
      return;
    }
    onSelectionChange(selectedIds.length === 1 && selectedIds[0] === entryId ? [] : [entryId]);
  };

  const handleOpen = (entry: CollectionEntry) => {
    const raw = rawById.get(entry.id);
    if (raw) onOpenEntry(raw);
  };

  return <div className="mp-external-body">
    <div className="mp-external-subbar">
      <FilesBreadcrumbs
        segments={breadcrumbs}
        label={copy.external.breadcrumbNavLabel}
        foldedLabel={zhCN.files.collapsedAncestorsLabel}
        menuLabel={zhCN.files.collapsedMenuLabel}
        onNavigate={onNavigateBreadcrumb}
      />
      <FilterChips ariaLabel={copy.external.filterAria} className="mp-external-chips">
        <FilterChip selected={filter === "all"} onClick={() => setFilter("all")}>{copy.external.filters.all}</FilterChip>
        <FilterChip selected={filter === "folder"} onClick={() => setFilter("folder")}>{copy.external.filters.folder}</FilterChip>
        <FilterChip selected={filter === "file"} onClick={() => setFilter("file")}>{copy.external.filters.file}</FilterChip>
      </FilterChips>
    </div>
    {loading && entries.length === 0 ? <LoadingState label={copy.external.loading} /> : null}
    {!loading && entries.length === 0 ? (
      <EmptyState icon="folder" title={copy.external.emptyFolder} description="" />
    ) : (
      <FileList
        items={entries}
        selectedIds={selectedIds}
        viewMode={viewMode}
        scopeKey={`${scopeKey}:${filter}`}
        labels={{
          collectionAriaLabel: copy.external.filesAria,
          colName: zhCN.files.colName,
          colSize: zhCN.files.colSize,
          colModified: zhCN.files.colModified,
          folderKindLabel: zhCN.folderKindLabel,
          starredLabel: zhCN.files.starredLabel,
          selectItemLabel: zhCN.shell.components.selectItem,
        }}
        onSelect={handleSelect}
        onClearSelection={() => onSelectionChange([])}
        onOpen={handleOpen}
        onSelectAllKey={onSelectAll}
      />
    )}
    {nextCursor ? (
      <div className="mp-external-more" ref={tailRef}>
        <Button variant="secondary" pending={loadingMore} disabled={loadingMore} onClick={onLoadMore}>
          {loadingMore ? copy.loadingMore : copy.external.loadMore}
        </Button>
      </div>
    ) : null}
  </div>;
}
