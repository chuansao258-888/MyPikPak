import { useMemo, useRef, useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import { selectAllCommand, usePagePanel } from "../../../components/page";
import {
  Button,
  EmptyState,
  FileList,
  Icon,
  PageHeader,
  SelectAllButton,
  SelectionActionBar,
  SelectionSummary,
  SelectionActionMenuItems,
  selectInList,
  type SelectionAction,
  type CollectionEntry,
} from "../../../components";
import { pinnedFileListLabels, zhCN } from "../../../locales/zh-CN";
import type { LocalPin } from "../state/types";
import { createWallpaperSelectionAction } from "./SelectionBar";

export interface PinnedEntriesPageProps {
  /** PIN-1-R1: the local pin list itself is the row source; nothing is fetched per row. */
  pins: readonly LocalPin[];
  canUnpin?: boolean;
  /**
   * CONS-R11: known size/modified for a pin, taken from already-loaded drive entries in memory.
   * The pin snapshot itself carries no metadata, so an absent entry renders an empty cell — never 「未知」.
   */
  knownMeta?: ReadonlyMap<string, { sizeLabel?: string; modifiedLabel?: string }>;
  onOpen: (pin: LocalPin) => void;
  onUnpin: (entryIds: string[]) => void;
  onSetWallpaper?: (entryId: string) => void;
}

export function PinnedEntriesPage({ pins, canUnpin = true, knownMeta, onOpen, onUnpin, onSetWallpaper }: PinnedEntriesPageProps) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [anchorId, setAnchorId] = useState<string | null>(null);
  const [context, setContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  const entryIds = useMemo(() => pins.map((pin) => pin.entryId), [pins]);
  // Set membership keeps pruning/includes O(n) over loaded ids — never a nested includes.
  const entryIdSet = useMemo(() => new Set(entryIds), [entryIds]);
  const selection = useMemo(() => selectedIds.filter((id) => entryIdSet.has(id)), [entryIdSet, selectedIds]);
  const selectionSet = useMemo(() => new Set(selection), [selection]);
  const items = useMemo<CollectionEntry[]>(() => pins.map((pin) => ({
    id: pin.entryId,
    name: pin.name,
    kind: pin.entryKind,
    category: pin.category,
    pinned: true,
    // CONS-R11: known size/modified when the caller has the drive entry in memory; empty otherwise (never 「未知」).
    sizeLabel: knownMeta?.get(pin.entryId)?.sizeLabel ?? "",
    modifiedLabel: knownMeta?.get(pin.entryId)?.modifiedLabel ?? "",
  })), [pins, knownMeta]);

  const pinById = useMemo(() => new Map(pins.map((pin) => [pin.entryId, pin])), [pins]);
  const selectedEntries = useMemo(() => selection
    .map((id) => pinById.get(id))
    .filter((pin): pin is LocalPin => Boolean(pin))
    .map((pin) => ({ id: pin.entryId, category: pin.category })), [pinById, selection]);
  const wallpaperAction = useMemo(
    () => createWallpaperSelectionAction(selectedEntries, onSetWallpaper),
    [onSetWallpaper, selectedEntries],
  );
  const groups: SelectionAction[][] = [[
    ...(canUnpin ? [{ id: "unpin", icon: <Icon name="pin" />, label: zhCN.files.unpin, onSelect: () => onUnpin(selection) }] : []),
    ...(wallpaperAction ? [wallpaperAction] : []),
  ]];

  const page = useRef<HTMLElement>(null);
  const selectIds = (ids: string[]) => { setSelectedIds(ids); setAnchorId(null); };
  // CONS-R5: Delete runs the same unpin as the bottom bar (CONS-R6). The pinned list has no rename.
  const onDeleteKey = canUnpin ? () => { if (selection.length > 0) onUnpin(selection); } : undefined;
  const pageMenu = usePagePanel({
    page, menuLabel: zhCN.files.pinnedBlankLabel,
    commands: [selectAllCommand({ ids: entryIds, selectedIds: selection, onChange: selectIds, label: zhCN.shell.components.selectAllLabel })],
    selection: { count: selection.length, onDelete: onDeleteKey },
  });

  const handleSelect = (entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    const next = selectInList(entryIds, { selectedIds, anchorId }, entryId, modifiers);
    setSelectedIds(next.selectedIds);
    setAnchorId(next.anchorId);
  };

  return (
    <section className="mp-page" ref={page} aria-label={zhCN.files.pinnedAriaLabel}>
      <PageHeader
        title={zhCN.files.pinnedTitle}
        rightSlot={<div className="mp-header-end">
          {/* SEL-R2: 全选/取消全选 before the trailing summary; SEL-R3 resets the anchor. */}
          <SelectAllButton ids={entryIds} selectedIds={selection} label={zhCN.shell.components.selectAllLabel} disabled={items.length === 0}
            onChange={selectIds} />
          <SelectionSummary count={selection.length} text={zhCN.files.selectionCountText(selection.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => selectIds([])} />
        </div>}
      />
      {items.length === 0 ? (
        <EmptyState icon="folder" title={zhCN.files.pinnedEmptyTitle} description={zhCN.files.pinnedEmptyDesc} />
      ) : (
        <FileList
          items={items}
          selectedIds={selection}
          viewMode="list"
          labels={pinnedFileListLabels}
          onSelect={handleSelect}
          onClearSelection={() => selectIds([])}
          onContext={(entry, anchor, x, y) => {
            if (!selectionSet.has(entry.id)) setSelectedIds([entry.id]);
            setContext({ anchor, x, y });
          }}
          onOpen={(entry) => {
            const pin = pinById.get(entry.id);
            if (pin) onOpen(pin);
          }}
          onSelectAllKey={() => selectIds(entryIds)}
          onDeleteKey={onDeleteKey}
          rowActions={canUnpin ? (entry) => (
            <Button variant="secondary" size="sm" aria-label={zhCN.files.unpinItemLabel(entry.name)} onClick={() => onUnpin([entry.id])}>
              {zhCN.files.unpin}
            </Button>
          ) : undefined}
        />
      )}
      <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selection.length > 0 && (canUnpin || Boolean(wallpaperAction))} groups={groups} />
      {context ? <DriveMenu className="mp-context-menu" label={zhCN.files.pinnedContextLabel} anchor={context.anchor}
        point={{ x: context.x, y: context.y }}
        onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }}>
        <SelectionActionMenuItems groups={groups} onSelect={(action) => { setContext(null); action.onSelect(); }} />
      </DriveMenu> : null}
      {pageMenu}
    </section>
  );
}
