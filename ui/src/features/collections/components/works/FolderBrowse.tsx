import type { DriveEntry } from "../../../../domain/drive";
import { FileList } from "../../../../components/FileList";
import { toCollectionEntry } from "../../collectionItems";
import type { CollectionViewMode } from "../../../../components/ContentHeader";

interface Props { entries: DriveEntry[]; view: CollectionViewMode; selected: string[]; scopeKey?: string; thumbnails: ReadonlyMap<string, string>; restoringIds?: ReadonlySet<string>; onOpen: (entry: DriveEntry) => void; onSelect: (id: string, additive: boolean) => void; onClearSelection?: () => void; onVisible: (items: readonly ReturnType<typeof toCollectionEntry>[]) => void; onContext: (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => void }
export function FolderBrowse({ entries, view, selected, scopeKey, thumbnails, restoringIds, onOpen, onSelect, onClearSelection, onVisible, onContext }: Props) {
  return <FileList items={entries.map(toCollectionEntry)} selectedIds={selected} viewMode={view} scopeKey={scopeKey} scrollSelector=".mp-cinema-stage" restoringIds={restoringIds} labels={{ collectionAriaLabel: "文件与文件夹列表", colName: "名称", colSize: "大小", colModified: "修改时间", folderKindLabel: "文件夹", starredLabel: "已加星标" }} onOpen={(item) => { const entry = entries.find((candidate) => candidate.id === item.id); if (entry) onOpen(entry); }} onSelect={(id, mods) => onSelect(id, mods.additive)} onClearSelection={onClearSelection} thumbnailUrls={thumbnails} onVisibleEntriesChange={onVisible} onContext={(item, anchor, x, y) => { const entry = entries.find((candidate) => candidate.id === item.id); if (entry) onContext(entry, anchor, x, y); }} />;
}
