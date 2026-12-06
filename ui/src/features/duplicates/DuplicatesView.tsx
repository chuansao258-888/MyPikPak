import { useEffect, useMemo, useRef, useState } from "react";
import {
  Button,
  EmptyState,
  FolderPickerDialog,
  InlineNotice,
  PageHeader,
  Spinner,
} from "../../components";
import { useVirtualRows } from "../../components/useVirtualRows";
import { useThumbnails } from "../../components/useThumbnails";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { formatByteSize } from "../../domain/format";
import type { DuplicateCategory, DuplicateEntry, DuplicateGroup, DuplicateScope, DuplicatesPort, KeepStrategy } from "../../domain/duplicates";
import { selectKeepEntries } from "../../domain/keepPolicy";
import { useDuplicates } from "./hooks/useDuplicates";
import { useDuplicateCleanup } from "./hooks/useDuplicateCleanup";
import { GroupCard } from "./components/GroupCard";
import { DuplicatesToolbar } from "./components/DuplicatesToolbar";
import { CleanupDialog } from "./components/CleanupDialog";
import { zhCN } from "../../locales/zh-CN";
import "./duplicates.css";

const t = zhCN.duplicates;

const duplicateGroupKey = (group: { contentHash: string; sizeBytes: number }) => `${group.contentHash}:${group.sizeBytes}`;
const EMPTY_GROUPS: readonly DuplicateGroup[] = [];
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
  const groups = useMemo(() => query.result?.groups ?? EMPTY_GROUPS, [query.result]);
  const keepPlanByGroup = useMemo(() => new Map(groups.map((group) => {
    const key = duplicateGroupKey(group);
    const manual = manualKeep[key];
    const policy = selectKeepEntries(group.entries, strategy, preferredFolder?.id);
    const protectedIds = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).map((entry) => entry.id);
    const keepIds = manual && group.entries.some((entry) => entry.id === manual)
      ? [...new Set([...protectedIds, manual])]
      : policy.keepIds;
    return [key, { keepIds, needsManualChoice: policy.needsManualChoice }] as const;
  })), [groups, manualKeep, preferredFolder?.id, strategy]);
  const keepByGroup = useMemo(
    () => new Map([...keepPlanByGroup].map(([key, plan]) => [key, plan.keepIds] as const)),
    [keepPlanByGroup],
  );
  const keepIds = useMemo(() => new Set([...keepByGroup.values()].flat()), [keepByGroup]);
  const deleteIds = useMemo(() => {
    const ids: string[] = [];
    for (const group of groups) {
      const keep = keepPlanByGroup.get(duplicateGroupKey(group))?.keepIds ?? [];
      if (!keep.length) continue;
      const keepSet = new Set(keep);
      for (const entry of group.entries) if (!keepSet.has(entry.id)) ids.push(entry.id);
    }
    return ids;
  }, [groups, keepPlanByGroup]);
  const deleteIdSet = useMemo(() => new Set(deleteIds), [deleteIds]);
  const deleteBytes = useMemo(
    () => groups.reduce((sum, group) => sum
      + group.entries.reduce((count, entry) => count + (deleteIdSet.has(entry.id) ? 1 : 0), 0) * group.sizeBytes, 0),
    [deleteIdSet, groups],
  );
  const memberships = useMemo(
    () => groups.reduce((count, group) => count
      + group.entries.reduce((n, entry) => n + (deleteIdSet.has(entry.id) && entry.inCollections > 0 ? 1 : 0), 0), 0),
    [deleteIdSet, groups],
  );
  const cleanup = useDuplicateCleanup(port, sessionId, () => { onContentRevision(); query.reload(); });
  const containerRef = useRef<HTMLDivElement>(null);
  const listBodyRef = useRef<HTMLDivElement>(null);
  const virtual = useVirtualRows({
    itemCount: groups.length,
    active,
    viewMode: "list",
    containerRef,
    listBodyRef,
    scrollSelector: ".mp-duplicates-scroll",
  });
  const start = virtual.startIndex;
  const end = virtual.endIndex;
  const visibleGroups = useMemo(() => groups.slice(start, end + 1), [end, groups, start]);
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
  const scopeLabel = viewScope.kind === "folder" ? t.scopeFolder : viewScope.kind === "entries" ? t.scopeEntries : t.scopeAll;
  return <section className="mp-duplicates-page" aria-label={t.title}>
    <PageHeader title={t.title} leading={<Button variant="ghost" onClick={onBack}>{t.back}</Button>} meta={scopeLabel} />
    <DuplicatesToolbar scope={viewScope} onScope={(next) => setViewScope(next)} category={category} onCategory={(value) => setCategory(value as DuplicateCategory | "")} minSize={minSize} onMinSize={setMinSize} strategy={strategy} onStrategy={(next) => { setStrategy(next); if (next === "preferred-folder") setFolderPickerOpen(true); }} />
    {strategy === "preferred-folder" && preferredFolder ? <div className="mp-duplicate-preferred-folder"><span>{t.preferredFolderPrefix}{preferredFolder.name}</span><Button variant="ghost" size="sm" onClick={() => setFolderPickerOpen(true)}>{t.changeFolder}</Button></div> : null}
    {coverage && coverage.filesWithHash < coverage.files ? <InlineNotice tone="warning" message={t.missingFingerprint(coverage.files - coverage.filesWithHash)} /> : null}
    {coverage?.building ? <InlineNotice tone="warning" message={t.indexUpdating} /> : null}
    <p className="mp-duplicates-summary">{t.summary(groups.length, formatByteSize(groups.reduce((sum, group) => sum + group.sizeBytes * Math.max(0, group.entries.length - 1), 0), "file", "", { compact: true }))}</p>
    {query.loading && !query.result ? <Spinner size="sm" label={t.searching} /> : null}
    {query.error ? <InlineNotice tone="error" message={query.error} action={<Button variant="secondary" size="sm" onClick={query.reload}>{t.retry}</Button>} /> : null}
    {!query.loading && query.result && groups.length === 0 ? <EmptyState icon="search" title={t.emptyTitle} description={t.emptyDescription} /> : null}
    {groups.length ? <div className="mp-duplicates-scroll" ref={containerRef}><div ref={listBodyRef} className="mp-duplicates-list" style={virtual.spacerStyle}>
      {visibleGroups.map((group) => {
        const key = duplicateGroupKey(group);
        const plan = keepPlanByGroup.get(key);
        const choices = plan?.keepIds ?? [];
        return <div className="mp-duplicate-virtual-row" key={`${group.contentHash}:${group.sizeBytes}`}>
          <GroupCard group={group} keepId={choices[0] ?? ""} keepIds={new Set(choices)} thumbnailUrl={coverUrl(group.entries[0]?.id ?? "")} onKeep={(id) => setManualKeep((current) => ({ ...current, [key]: id }))} onOpenFolder={onOpenFolder} />
          {plan?.needsManualChoice && !manualKeep[key] ? <span className="mp-sr-only">{t.needsManualChoice}</span> : null}
        </div>;
      })}
    </div></div> : null}
    {deleteIds.length ? <div className="mp-duplicates-cleanup-bar"><span>{t.cleanupBar(deleteIds.length, formatByteSize(deleteBytes, "file", "", { compact: true }))}</span><Button variant="secondary" onClick={() => cleanup.setConfirmation(true)}>{t.moveToTrash}</Button></div> : null}
    {cleanup.notice ? <InlineNotice tone="warning" message={t.cleanupNotice(cleanup.notice.succeeded.length, cleanup.notice.failed, cleanup.notice.unknown)} action={<span className="mp-duplicate-notice-actions">{cleanup.notice.retryIds.length ? <Button variant="secondary" size="sm" disabled={cleanup.pending} onClick={() => void cleanup.cleanup(groups, keepIds, cleanup.notice!.retryIds)}>{t.retryFailed}</Button> : null}{cleanup.notice.succeeded.length ? <Button variant="secondary" size="sm" disabled={cleanup.pending} onClick={() => void cleanup.undo()}>{t.undo}</Button> : null}</span>} /> : null}
    <CleanupDialog open={cleanup.confirmation} count={deleteIds.length} bytes={deleteBytes} membershipCount={memberships} pending={cleanup.pending} onCancel={() => cleanup.setConfirmation(false)} onConfirm={() => void cleanup.cleanup(groups, keepIds, deleteIds)} />
    {drivePort.listFolders ? <FolderPickerDialog open={folderPickerOpen} mode="move" sourceIds={[]} sessionId={sessionId} labels={t.folderPicker} listFolders={(input) => drivePort.listFolders!(input)} onClose={() => setFolderPickerOpen(false)} onConfirm={(folder) => { setPreferredFolder(folder); setFolderPickerOpen(false); }} /> : null}
  </section>;
}
