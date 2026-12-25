import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  ActionTray,
  Button,
  EmptyState,
  ErrorState,
  FilterChip,
  FilterChips,
  FolderPickerDialog,
  Icon,
  IconButton,
  InlineNotice,
  PageHeader,
  LoadingState,
  ProgressBar,
  SelectAllButton,
  SortMenu,
  useCompactViewport,
} from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { PAGE_KEYS } from "../../components/shortcuts";
import { Truncate } from "../../components/Truncate";
import { useThumbnails } from "../../components/useThumbnails";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { formatByteSize } from "../../domain/format";
import type { DuplicateCategory, DuplicateEntry, DuplicateGroup, DuplicateScope, DuplicatesPort, KeepStrategy } from "../../domain/duplicates";
import { selectKeepEntries } from "../../domain/keepPolicy";
import { useDuplicates } from "./hooks/useDuplicates";
import { useDuplicateCleanup } from "./hooks/useDuplicateCleanup";
import { GroupCard } from "./components/GroupCard";
import { DuplicatesToolbar } from "./components/DuplicatesToolbar";
import { MIN_SIZE_OPTIONS, STRATEGY_OPTIONS } from "./components/duplicatesFilterOptions";
import { CleanupDialog } from "./components/CleanupDialog";
import { zhCN } from "../../locales/zh-CN";
import "./duplicates.css";

const t = zhCN.duplicates;
const PAGE_STEP = 40;

const CATEGORY_CHIPS: readonly { value: DuplicateCategory | ""; label: string }[] = [
  { value: "", label: t.allCategories },
  { value: "video", label: t.categoryVideo },
  { value: "image", label: t.categoryImage },
  { value: "audio", label: t.categoryAudio },
  { value: "doc", label: t.categoryDoc },
  { value: "archive", label: t.categoryArchive },
  { value: "other", label: t.categoryOther },
];

const duplicateGroupKey = (group: { contentHash: string; sizeBytes: number }) => `${group.contentHash}:${group.sizeBytes}`;
const EMPTY_GROUPS: readonly DuplicateGroup[] = [];
type DuplicateDrivePort = ThumbnailPort & {
  listFolders?(input: { expectedSessionId: string; parentId: string | null; cursor?: string | null }): Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
};

export function DuplicatesView({ port, drivePort, sessionId, scope, active = true, onBack, onOpenFolder, onContentRevision }: {
  port: DuplicatesPort; drivePort: DuplicateDrivePort; sessionId: string; scope: DuplicateScope; active?: boolean; onBack: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void; onContentRevision: () => void;
}) {
  const initialFolderScopeRef = useRef<DuplicateScope | null>(scope.kind === "folder" ? scope : null);
  const compact = useCompactViewport();
  const [category, setCategory] = useState<DuplicateCategory | "">("");
  const [minSize, setMinSize] = useState(1_048_576);
  const [viewScope, setViewScope] = useState(scope);
  const [strategy, setStrategy] = useState<KeepStrategy>("oldest");
  const [preferredFolder, setPreferredFolder] = useState<{ id: string | null; name: string } | null>(null);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [manualKeep, setManualKeep] = useState<Record<string, string[]>>({});
  const [skippedGroups, setSkippedGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [visibleLimit, setVisibleLimit] = useState(PAGE_STEP);
  const [pendingSingleGroup, setPendingSingleGroup] = useState<{ ids: string[]; bytes: number; memberships: number } | null>(null);
  const [skippedOpen, setSkippedOpen] = useState(false);
  const skippedListId = useId();

  const categoryList = useMemo(() => category ? [category] : [], [category]);
  const query = useDuplicates(port, sessionId, viewScope, categoryList, minSize);
  const groups = useMemo(() => query.result?.groups ?? EMPTY_GROUPS, [query.result]);

  const keepPlanByGroup = useMemo(() => new Map(groups.map((group) => {
    const key = duplicateGroupKey(group);
    const manual = manualKeep[key];
    const policy = selectKeepEntries(group.entries, strategy, preferredFolder?.id);
    const validManual = manual?.filter((id) => group.entries.some((entry) => entry.id === id)) ?? [];
    const keepIds = validManual.length > 0 ? validManual : policy.keepIds;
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
      const key = duplicateGroupKey(group);
      if (skippedGroups.has(key)) continue;
      const keep = keepPlanByGroup.get(key)?.keepIds ?? [];
      if (!keep.length) continue;
      const keepSet = new Set(keep);
      for (const entry of group.entries) if (!keepSet.has(entry.id)) ids.push(entry.id);
    }
    return ids;
  }, [groups, keepPlanByGroup, skippedGroups]);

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
  useEffect(() => { setSkippedOpen(false); }, [cleanup.notice]);
  const visibleGroups = useMemo(() => groups.slice(0, visibleLimit), [groups, visibleLimit]);
  const thumbnails = useThumbnails({ sessionId, drivePort, scope: query.result?.generation ?? 0 });
  const visibleEntries = useMemo(
    () => visibleGroups.flatMap((group) => group.entries.slice(0, 1).map((entry) => ({
      id: entry.id, name: entry.name, kind: "file" as const, category: (category || "other") as "video" | "image" | "audio" | "doc" | "archive" | "other",
      sizeLabel: formatByteSize(group.sizeBytes, "file", "", { compact: true }), modifiedLabel: entry.modifiedAt ?? "", modifiedAt: entry.modifiedAt, starred: entry.starred,
    }))),
    [category, visibleGroups],
  );
  useEffect(() => { if (active) thumbnails.onVisibleEntriesChange(visibleEntries); }, [active, thumbnails.onVisibleEntriesChange, visibleEntries]);

  const handleToggleKeep = (group: DuplicateGroup, entryId: string) => {
    const key = duplicateGroupKey(group);
    const currentKeep = keepPlanByGroup.get(key)?.keepIds ?? [];
    const protectedIds = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).map((entry) => entry.id);
    const isCurrentlyKept = currentKeep.includes(entryId);
    if (isCurrentlyKept) {
      if (currentKeep.length <= 1) return;
      setManualKeep((prev) => ({ ...prev, [key]: currentKeep.filter((id) => id !== entryId) }));
      return;
    }
    if (group.entries.length === 2) {
      setManualKeep((prev) => ({ ...prev, [key]: [...new Set([...protectedIds, entryId])] }));
    } else {
      setManualKeep((prev) => ({ ...prev, [key]: [...new Set([...currentKeep, entryId])] }));
    }
  };

  const handleToggleGroup = (key: string, include: boolean) => {
    setSkippedGroups((current) => {
      const next = new Set(current);
      if (include) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const groupKeys = useMemo(() => groups.map(duplicateGroupKey), [groups]);
  const includedKeys = groupKeys.filter((key) => !skippedGroups.has(key));
  const includeGroups = (keys: string[]) => {
    const included = new Set(keys);
    setSkippedGroups(new Set(groupKeys.filter((key) => !included.has(key))));
  };
  const pageRef = useRef<HTMLElement>(null);
  const pageMenu = usePagePanel({
    page: pageRef, active, menuLabel: t.blankMenuLabel, onBack,
    commands: [
      selectAllCommand({ ids: groupKeys, selectedIds: includedKeys, onChange: includeGroups,
        disabled: groups.length < 2, label: (all) => (all ? t.clearAllGroups : t.selectAllGroups) }),
      refreshCommand({ label: t.rescan, disabled: query.loading, onSelect: query.reload }),
    ],
  });
  const coverUrl = (id: string) => thumbnails.thumbnailUrls.get(id) ?? null;
  const coverage = query.result?.coverage;
  const scopeLabel = viewScope.kind === "folder" ? t.scopeFolder : viewScope.kind === "entries" ? t.scopeEntries : t.scopeAll;
  const confirmCount = pendingSingleGroup ? pendingSingleGroup.ids.length : deleteIds.length;
  const confirmBytes = pendingSingleGroup ? pendingSingleGroup.bytes : deleteBytes;
  const confirmMemberships = pendingSingleGroup ? pendingSingleGroup.memberships : memberships;

  const progressLabel = cleanup.progress
    ? cleanup.progress.phase === "verifying"
      ? t.verifyingProgress(cleanup.progress.done, cleanup.progress.total)
      : cleanup.progress.phase === "trashing"
        ? t.trashingProgress(cleanup.progress.done, cleanup.progress.total)
        : t.restoringProgress(cleanup.progress.done, cleanup.progress.total)
    : null;

  return (
    <section className="mp-duplicates-page mp-page" ref={pageRef} aria-label={t.title}>
      <PageHeader
        title={t.title}
        leading={
          <IconButton size="md" appearance="glass" label={t.back} className="mp-files-back-btn mp-lit mp-press" onClick={onBack}>
            <Icon name="chevron-left" size={16} />
          </IconButton>
        }
        meta={scopeLabel}
        tools={
          <div className="mp-duplicates-header-actions">
            {groups.length > 1 ? (
              <SelectAllButton ids={groupKeys} selectedIds={includedKeys} onChange={includeGroups}
                label={(all) => (all ? t.clearAllGroups : t.selectAllGroups)} />
            ) : null}
            <IconButton size="sm" label={t.rescan} shortcut={PAGE_KEYS.refresh} className="mp-glass mp-lit mp-press" disabled={query.loading} onClick={query.reload}>
              <Icon name="refresh" size={15} />
            </IconButton>
            {compact ? (
              <SortMenu
                label={t.filterAriaLabel}
                compact
                popoverClassName="mp-sort-popover mp-duplicates-filter-menu"
                compactTrigger={{
                  icon: "filter",
                  iconSize: 15,
                  buttonSize: "sm",
                  className: "mp-glass mp-lit mp-press mp-duplicates-filter-trigger",
                }}
                groups={[
                  {
                    key: "min-size",
                    heading: t.minSizeLabel,
                    value: String(minSize),
                    options: MIN_SIZE_OPTIONS.map((option) => ({ value: String(option.value), label: option.label })),
                    onChange: (next) => { setMinSize(Number(next)); setVisibleLimit(PAGE_STEP); },
                  },
                  {
                    key: "strategy",
                    heading: t.strategyLabel,
                    value: strategy,
                    options: STRATEGY_OPTIONS,
                    onChange: (next) => {
                      const nextStrategy = next as KeepStrategy;
                      setStrategy(nextStrategy);
                      if (nextStrategy === "preferred-folder") setFolderPickerOpen(true);
                    },
                  },
                ]}
              />
            ) : null}
          </div>
        }
        filters={
          <div className="mp-duplicates-filters">
            <FilterChips ariaLabel={t.categoryLabel}>
              {CATEGORY_CHIPS.map((chip) => (
                <FilterChip
                  key={chip.value || "all"}
                  selected={category === chip.value}
                  className="mp-press"
                  onClick={() => { setCategory(chip.value); setVisibleLimit(PAGE_STEP); }}
                >
                  {chip.label}
                </FilterChip>
              ))}
            </FilterChips>
            <DuplicatesToolbar
              compact={compact}
              scope={viewScope}
              folderScope={initialFolderScopeRef.current}
              onScope={(next) => { setViewScope(next); setVisibleLimit(PAGE_STEP); }}
              minSize={minSize}
              onMinSize={(next) => { setMinSize(next); setVisibleLimit(PAGE_STEP); }}
              strategy={strategy}
              onStrategy={(next) => { setStrategy(next); if (next === "preferred-folder") setFolderPickerOpen(true); }}
            />
          </div>
        }
      />

      <div className="mp-duplicates-canvas">
      {strategy === "preferred-folder" && preferredFolder ? (
        <div className="mp-duplicate-preferred-folder">
          <span>{t.preferredFolderPrefix}{preferredFolder.name}</span>
          <Button variant="ghost" size="sm" onClick={() => setFolderPickerOpen(true)}>{t.changeFolder}</Button>
        </div>
      ) : null}

      {coverage && coverage.filesWithHash < coverage.files ? (
        <InlineNotice tone="warning" message={t.missingFingerprint(coverage.files - coverage.filesWithHash)} />
      ) : null}
      {coverage?.building ? <InlineNotice tone="warning" message={t.indexUpdating} /> : null}

      {/* UI-48: a count only beside groups; before the answer or after a failure 共 0 组 would be a claim. */}
      {groups.length > 0 ? (
        <p className="mp-duplicates-summary">
          {t.summary(groups.length, formatByteSize(groups.reduce((sum, group) => sum + group.sizeBytes * Math.max(0, group.entries.length - 1), 0), "file", "", { compact: true }))}
        </p>
      ) : null}

      {query.loading && !query.result ? <LoadingState label={t.searching} /> : null}
      {query.error ? (query.result ? (
        <ErrorState variant="inline" title={t.findFailed} description={query.error}
          retryLabel={t.retry} onRetry={query.reload} retrying={query.loading} />
      ) : (
        <ErrorState title={query.error} description={t.findFailedDescription}
          retryLabel={t.retry} onRetry={query.reload} retrying={query.loading} />
      )) : null}
      {!query.loading && query.result && groups.length === 0 ? (
        <EmptyState icon="search" title={t.emptyTitle} description={t.emptyDescription} />
      ) : null}

      {groups.length ? (
        <div className="mp-duplicates-list">
          {visibleGroups.map((group) => {
            const key = duplicateGroupKey(group);
            const plan = keepPlanByGroup.get(key);
            const choices = plan?.keepIds ?? [];
            const choiceSet = new Set(choices);
            const groupDeleteEntries = group.entries.filter((entry) => !choiceSet.has(entry.id));
            return (
              <GroupCard
                key={key}
                group={group}
                included={!skippedGroups.has(key)}
                keepId={choices[0] ?? ""}
                keepIds={choiceSet}
                thumbnailUrl={coverUrl(group.entries[0]?.id ?? "")}
                pending={cleanup.pending}
                onToggleInclude={(checked) => handleToggleGroup(key, checked)}
                onKeep={(id) => handleToggleKeep(group, id)}
                onCleanGroup={() => {
                  setPendingSingleGroup({
                    ids: groupDeleteEntries.map((entry) => entry.id),
                    bytes: groupDeleteEntries.length * group.sizeBytes,
                    memberships: groupDeleteEntries.filter((entry) => entry.inCollections > 0).length,
                  });
                  cleanup.setConfirmation(true);
                }}
                onOpenFolder={onOpenFolder}
              />
            );
          })}
          {groups.length > visibleLimit ? (
            <div className="mp-duplicates-load-more">
              <Button variant="glass" onClick={() => setVisibleLimit((n) => n + PAGE_STEP)}>
                {t.loadMore(groups.length - visibleLimit)}
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}

      {cleanup.notice ? (
        <>
          <InlineNotice
            tone="warning"
            message={t.cleanupNotice(
              cleanup.notice.succeeded.length,
              cleanup.notice.skipped.length,
              Math.max(0, cleanup.notice.failed - cleanup.notice.skipped.length),
              cleanup.notice.unknown,
              cleanup.notice.skipped.filter((file) => file.unverified).length,
            )}
            action={
              <span className="mp-duplicate-notice-actions">
                {cleanup.notice.retryIds.length ? (
                  <Button variant="secondary" size="sm" pending={cleanup.pending} onClick={() => void cleanup.cleanup(groups, keepIds, cleanup.notice!.retryIds)}>
                    {t.retryFailed}
                  </Button>
                ) : null}
                {cleanup.notice.succeeded.length ? (
                  <Button variant="secondary" size="sm" pending={cleanup.pending} onClick={() => void cleanup.undo()}>
                    {t.undo}
                  </Button>
                ) : null}
              </span>
            }
          />
          {cleanup.notice.skipped.length ? (
            <div className="mp-duplicate-skipped">
              <Button variant="ghost" size="sm" className="mp-duplicate-skipped-toggle"
                aria-expanded={skippedOpen} aria-controls={skippedListId}
                onClick={() => setSkippedOpen((open) => !open)}>
                {t.skippedListToggle(cleanup.notice.skipped.length)}
              </Button>
              {skippedOpen ? (
                <ul id={skippedListId} className="mp-duplicate-skipped-list" aria-label={t.skippedListAria}>
                  {cleanup.notice.skipped.map((file) => <Truncate as="li" key={file.key} text={file.name} />)}
                </ul>
              ) : null}
            </div>
          ) : null}
        </>
      ) : null}

      <ActionTray
        menuLabel={zhCN.shell.components.selectionMenuLabel}
        open={Boolean(deleteIds.length || cleanup.progress)}
        summary={t.cleanupBar(deleteIds.length, formatByteSize(deleteBytes, "file", "", { compact: true }))}
        progress={cleanup.progress && progressLabel ? (
          <div className="mp-duplicates-progress">
            <ProgressBar
              value={cleanup.progress.total > 0 ? cleanup.progress.done / cleanup.progress.total : 0}
              label={progressLabel}
            />
            <span>{progressLabel}</span>
          </div>
        ) : undefined}
        actions={[{
          id: "trash",
          label: t.moveToTrash,
          tone: "danger",
          disabled: cleanup.pending || deleteIds.length === 0,
          onSelect: () => { setPendingSingleGroup(null); cleanup.setConfirmation(true); },
        }]}
      />
      </div>

      <CleanupDialog
        open={cleanup.confirmation}
        count={confirmCount}
        bytes={confirmBytes}
        membershipCount={confirmMemberships}
        pending={cleanup.pending}
        onCancel={() => { setPendingSingleGroup(null); cleanup.setConfirmation(false); }}
        onConfirm={() => {
          const targetIds = pendingSingleGroup ? pendingSingleGroup.ids : deleteIds;
          setPendingSingleGroup(null);
          void cleanup.cleanup(groups, keepIds, targetIds);
        }}
      />

      {drivePort.listFolders ? (
        <FolderPickerDialog
          open={folderPickerOpen}
          mode="move"
          sourceIds={[]}
          sessionId={sessionId}
          labels={t.folderPicker}
          listFolders={(input) => drivePort.listFolders!(input)}
          onClose={() => setFolderPickerOpen(false)}
          onConfirm={(folder) => { setPreferredFolder(folder); setFolderPickerOpen(false); }}
        />
      ) : null}
      {pageMenu}
    </section>
  );
}
