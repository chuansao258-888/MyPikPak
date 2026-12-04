import { useMemo, useState } from "react";
import {
  Button,
  EmptyState,
  FileList,
  Icon,
  PageHeader,
  SelectionActionBar,
  SelectionCount,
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
        rightSlot={selection.length > 0 && items.length > 0 ? (
          <div className="mp-selection-header">
            <SelectionCount count={selection.length} text={zhCN.files.selectionCountText(selection.length)} />
            <button type="button" className="mp-selection-toggle mp-press"
              aria-label={zhCN.files.toggleAllSelectionLabel(selection.length === items.length)}
              title={zhCN.files.toggleAllSelectionLabel(selection.length === items.length)}
              onClick={() => setSelectedIds(selection.length === items.length ? [] : entryIds)}>
              <Icon name="minus-circle" size={20} />
            </button>
          </div>
        ) : undefined}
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
      <SelectionActionBar open={selection.length > 0 && canUnpin} groups={[
        canUnpin ? [{ id: "unpin", icon: <Icon name="pin" />, label: "取消固定",
          onSelect: () => onUnpin(selection) }] : [],
      ]} />
    </section>
  );
}
