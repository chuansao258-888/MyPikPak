import { useMemo, useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import {
  Button,
  EmptyState,
  FileList,
  Icon,
  PageHeader,
  SelectionActionBar,
  SelectionSummary,
  SelectionActionMenuItems,
  type SelectionAction,
  type CollectionEntry,
} from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { LocalPin } from "../state/types";

export interface PinnedEntriesPageProps {
  /** PIN-1-R1: the local pin list itself is the row source; nothing is fetched per row. */
  pins: readonly LocalPin[];
  canUnpin?: boolean;
  onOpen: (pin: LocalPin) => void;
  onUnpin: (entryIds: string[]) => void;
}

export function PinnedEntriesPage({ pins, canUnpin = true, onOpen, onUnpin }: PinnedEntriesPageProps) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [anchorId, setAnchorId] = useState<string | null>(null);
  const [context, setContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  const entryIds = useMemo(() => pins.map((pin) => pin.entryId), [pins]);
  const selection = useMemo(() => selectedIds.filter((id) => entryIds.includes(id)), [entryIds, selectedIds]);
  const items = useMemo<CollectionEntry[]>(() => pins.map((pin) => ({
    id: pin.entryId,
    name: pin.name,
    kind: pin.entryKind,
    category: pin.category,
    pinned: true,
    sizeLabel: zhCN.unknownMeta,
    modifiedLabel: zhCN.unknownMeta,
  })), [pins]);

  const pinById = useMemo(() => new Map(pins.map((pin) => [pin.entryId, pin])), [pins]);
  const groups: SelectionAction[][] = [canUnpin ? [{ id: "unpin", icon: <Icon name="pin" />, label: "取消固定",
    onSelect: () => onUnpin(selection) }] : []];

  const handleSelect = (entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    const target = entryIds.indexOf(entryId);
    if (target < 0) return;
    const anchor = anchorId === null ? -1 : entryIds.indexOf(anchorId);
    if (modifiers.range && anchor >= 0) {
      const range = entryIds.slice(Math.min(anchor, target), Math.max(anchor, target) + 1);
      setSelectedIds((previous) => (modifiers.additive ? [...new Set([...previous, ...range])] : range));
      return;
    }
    if (!modifiers.additive) {
      setSelectedIds([entryId]);
    } else {
      setSelectedIds((previous) => (previous.includes(entryId) ? previous.filter((id) => id !== entryId) : [...previous, entryId]));
    }
    setAnchorId(entryId);
  };

  return (
    <section className="mp-page" aria-label="已固定">
      <PageHeader
        title="已固定"
        rightSlot={<SelectionSummary count={selection.length} text={zhCN.files.selectionCountText(selection.length)}
          clearLabel={zhCN.bubble.clearSelection} onClear={() => setSelectedIds([])} />}
      />
      {items.length === 0 ? (
        <EmptyState icon="folder" title="尚无固定的项目" description="在文件或文件夹上选择「固定」，它就会出现在这里。" />
      ) : (
        <FileList
          items={items}
          selectedIds={selection}
          viewMode="list"
          labels={{
            collectionAriaLabel: "已固定的项目列表",
            colName: zhCN.files.colName,
            colSize: zhCN.files.colSize,
            colModified: zhCN.files.colModified,
            folderKindLabel: zhCN.folderKindLabel,
            starredLabel: zhCN.files.starredLabel,
          }}
          onSelect={handleSelect}
          onClearSelection={() => setSelectedIds([])}
          onContext={(entry, anchor, x, y) => {
            if (!selection.includes(entry.id)) setSelectedIds([entry.id]);
            setContext({ anchor, x, y });
          }}
          onOpen={(entry) => {
            const pin = pinById.get(entry.id);
            if (pin) onOpen(pin);
          }}
          rowActions={canUnpin ? (entry) => (
            <Button variant="secondary" size="sm" aria-label={`取消固定 ${entry.name}`} onClick={() => onUnpin([entry.id])}>
              取消固定
            </Button>
          ) : undefined}
        />
      )}
      <SelectionActionBar open={selection.length > 0 && canUnpin} groups={groups} />
      {context ? <DriveMenu className="mp-context-menu" label="固定条目操作" anchor={context.anchor}
        position={{ left: Math.max(0, Math.min(context.x, window.innerWidth - 223)), top: Math.max(0, Math.min(context.y, window.innerHeight - 80)) }}
        onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }}>
        <SelectionActionMenuItems groups={groups} onSelect={(action) => { setContext(null); action.onSelect(); }} />
      </DriveMenu> : null}
    </section>
  );
}
