import { useEffect, useMemo, useRef, useState } from "react";
import { Button, FolderPickerDialog, InlineNotice } from "../../components";
import { useVirtualRows } from "../../components/useVirtualRows";
import { useThumbnails } from "../../components/useThumbnails";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { formatByteSize } from "../../domain/format";
import type { DuplicateCategory, DuplicateEntry, DuplicateScope, DuplicatesPort, KeepStrategy } from "../../domain/duplicates";
import { selectKeepEntries } from "../../domain/keepPolicy";
import { useDuplicates } from "./hooks/useDuplicates";
import { useDuplicateCleanup } from "./hooks/useDuplicateCleanup";
import { GroupCard } from "./components/GroupCard";
import { DuplicatesToolbar } from "./components/DuplicatesToolbar";
import { CleanupDialog } from "./components/CleanupDialog";
import "./duplicates.css";

const duplicateGroupKey = (group: { contentHash: string; sizeBytes: number }) => `${group.contentHash}:${group.sizeBytes}`;
type DuplicateDrivePort = ThumbnailPort & {
  listFolders?(input: { expectedSessionId: string; parentId: string | null; cursor?: string | null }): Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
};

export function DuplicatesView({ port, drivePort, sessionId, scope, active = true, onBack, onOpenFolder, onContentRevision }: {
  port: DuplicatesPort; drivePort: DuplicateDrivePort; sessionId: string; scope: DuplicateScope; active?: boolean; onBack: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void; onContentRevision: () => void;
}) {
  const [category, setCategory] = useState<DuplicateCategory | "">("");
  const [minSize, setMinSize] = useState(1_048_576);
  const [viewScope, setViewScope] = useState(scope);
  const [strategy, setStrategy] = useState<KeepStrategy>("oldest");
  const [preferredFolder, setPreferredFolder] = useState<{ id: string | null; name: string } | null>(null);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [manualKeep, setManualKeep] = useState<Record<string, string>>({});
  const categoryList = useMemo(() => category ? [category] : [], [category]);
  const query = useDuplicates(port, sessionId, viewScope, categoryList, minSize);
  const groups = query.result?.groups ?? [];
  const keepByGroup = useMemo(() => new Map(groups.map((group) => {
    const key = duplicateGroupKey(group);
    const manual = manualKeep[key];
    const policy = selectKeepEntries(group.entries, strategy, preferredFolder?.id);
    const protectedIds = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).map((entry) => entry.id);
    return [key, manual && group.entries.some((entry) => entry.id === manual)
      ? [...new Set([...protectedIds, manual])]
      : policy.keepIds] as const;
  })), [groups, manualKeep, preferredFolder?.id, strategy]);
  const keepIds = useMemo(() => new Set([...keepByGroup.values()].flat()), [keepByGroup]);
  const deleteIds = useMemo(() => groups.flatMap((group) => group.entries.filter((entry) => {
    const keep = keepByGroup.get(duplicateGroupKey(group)) ?? [];
    return keep.length > 0 && !keep.includes(entry.id);
  }).map((entry) => entry.id)), [groups, keepByGroup]);
  const deleteBytes = groups.reduce((sum, group) => sum + group.entries.filter((entry) => deleteIds.includes(entry.id)).length * group.sizeBytes, 0);
  const memberships = groups.flatMap((group) => group.entries.filter((entry) => deleteIds.includes(entry.id) && entry.inCollections > 0)).length;
  const cleanup = useDuplicateCleanup(port, sessionId, () => { onContentRevision(); query.reload(); });
  const containerRef = useRef<HTMLDivElement>(null);
  const listBodyRef = useRef<HTMLDivElement>(null);
  const virtual = useVirtualRows({ itemCount: groups.length, active, viewMode: "list", containerRef, listBodyRef });
  const start = virtual.startIndex;
  const end = virtual.endIndex;
  const visibleGroups = groups.slice(start, end + 1);
  const thumbnails = useThumbnails({ sessionId, drivePort, scope: query.result?.generation ?? 0 });
  const visibleEntries = useMemo(
    () => visibleGroups.flatMap((group) => group.entries.slice(0, 2).map((entry) => ({
      id: entry.id, name: entry.name, kind: "file" as const, category: "other" as const,
      sizeLabel: formatByteSize(group.sizeBytes, "file", "", { compact: true }), modifiedLabel: entry.modifiedAt ?? "", modifiedAt: entry.modifiedAt, starred: entry.starred,
    }))),
    [visibleGroups],
  );
  useEffect(() => { if (active) thumbnails.onVisibleEntriesChange(visibleEntries); }, [active, thumbnails.onVisibleEntriesChange, visibleEntries]);
  const coverUrl = (id: string) => thumbnails.thumbnailUrls.get(id) ?? null;
  const coverage = query.result?.coverage;
  return <section className="mp-duplicates-page" aria-label="重复文件">
    <header className="mp-duplicates-heading"><Button variant="ghost" onClick={onBack}>返回</Button><div><h1>重复文件</h1><p>{viewScope.kind === "folder" ? "当前文件夹及其子文件夹" : viewScope.kind === "entries" ? "所选文件" : "全部文件"}</p></div></header>
    <DuplicatesToolbar scope={viewScope} onScope={(next) => setViewScope(next)} category={category} onCategory={(value) => setCategory(value as DuplicateCategory | "")} minSize={minSize} onMinSize={setMinSize} strategy={strategy} onStrategy={(next) => { setStrategy(next); if (next === "preferred-folder") setFolderPickerOpen(true); }} />
    {strategy === "preferred-folder" && preferredFolder ? <div className="mp-duplicate-preferred-folder"><span>优先保留：{preferredFolder.name}</span><Button variant="ghost" size="sm" onClick={() => setFolderPickerOpen(true)}>更改文件夹</Button></div> : null}
    {coverage && coverage.filesWithHash < coverage.files ? <InlineNotice tone="warning" message={`${coverage.files - coverage.filesWithHash} 个文件尚无指纹，结果可能不完整。请重建索引。`} /> : null}
    {coverage?.building ? <InlineNotice tone="warning" message="索引更新中，结果可能不完整。" /> : null}
    <p className="mp-duplicates-summary">共 {groups.length} 组 · 可释放 {formatByteSize(groups.reduce((sum, group) => sum + group.sizeBytes * Math.max(0, group.entries.length - 1), 0), "file", "", { compact: true })}</p>
    {query.loading && !query.result ? <p role="status">正在查找重复文件…</p> : null}
    {query.error ? <InlineNotice tone="error" message={query.error} action={<Button variant="secondary" size="sm" onClick={query.reload}>重试</Button>} /> : null}
    {!query.loading && query.result && groups.length === 0 ? <div className="mp-duplicates-empty"><strong>没有找到重复文件</strong><p>可调整类型或最小大小筛选条件。</p></div> : null}
    {groups.length ? <div className="mp-duplicates-scroll" ref={containerRef}><div ref={listBodyRef} className="mp-duplicates-list" style={virtual.spacerStyle}>
      {visibleGroups.map((group) => {
        const key = duplicateGroupKey(group);
        const choices = keepByGroup.get(key) ?? [];
        const automatic = selectKeepEntries(group.entries, strategy, preferredFolder?.id);
        return <div className="mp-duplicate-virtual-row" key={`${group.contentHash}:${group.sizeBytes}`}>
          <GroupCard group={group} keepId={choices[0] ?? ""} keepIds={new Set(choices)} thumbnailUrl={coverUrl(group.entries[0]?.id ?? "")} onKeep={(id) => setManualKeep((current) => ({ ...current, [key]: id }))} onOpenFolder={onOpenFolder} />
          {automatic.needsManualChoice && !manualKeep[key] ? <span className="mp-sr-only">多份受保护，请手动选择</span> : null}
        </div>;
      })}
    </div></div> : null}
    {deleteIds.length ? <div className="mp-duplicates-cleanup-bar"><span>已标记 {deleteIds.length} 个 · 可释放 {formatByteSize(deleteBytes, "file", "", { compact: true })}</span><Button variant="secondary" onClick={() => cleanup.setConfirmation(true)}>移入回收站</Button></div> : null}
    {cleanup.notice ? <InlineNotice tone="warning" message={`已移入回收站 ${cleanup.notice.succeeded.length} 个，失败 ${cleanup.notice.failed} 个，结果未知 ${cleanup.notice.unknown} 个。`} action={<span className="mp-duplicate-notice-actions">{cleanup.notice.retryIds.length ? <Button variant="secondary" size="sm" disabled={cleanup.pending} onClick={() => void cleanup.cleanup(groups, keepIds, cleanup.notice!.retryIds)}>重试失败项</Button> : null}{cleanup.notice.succeeded.length ? <Button variant="secondary" size="sm" disabled={cleanup.pending} onClick={() => void cleanup.undo()}>撤销</Button> : null}</span>} /> : null}
    <CleanupDialog open={cleanup.confirmation} count={deleteIds.length} bytes={deleteBytes} membershipCount={memberships} pending={cleanup.pending} onCancel={() => cleanup.setConfirmation(false)} onConfirm={() => void cleanup.cleanup(groups, keepIds, deleteIds)} />
    {drivePort.listFolders ? <FolderPickerDialog open={folderPickerOpen} mode="move" sourceIds={[]} sessionId={sessionId} labels={{ title: "选择优先保留的文件夹", rootLabel: "全部文件", backLabel: "返回", currentLocationLabel: (name) => `当前位置：${name}`, loadingLabel: "正在读取文件夹…", emptyLabel: "没有子文件夹", retryLabel: "重试", reloadLabel: "重新读取", confirmLabel: "选择文件夹", cancelLabel: "取消" }} listFolders={(input) => drivePort.listFolders!(input)} onClose={() => setFolderPickerOpen(false)} onConfirm={(folder) => { setPreferredFolder(folder); setFolderPickerOpen(false); }} /> : null}
  </section>;
}
