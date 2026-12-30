import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  ActionTray,
  Button,
  EmptyState,
  ErrorState,
  FilterChip,
  FilterChips,
  Icon,
  IconButton,
  InlineNotice,
  MenuItem,
  PageHeader,
  LoadingState,
  ProgressBar,
  SelectAllButton,
  SortMenu,
  useCompactViewport,
} from "../../components";
import { DriveMenuSeparator } from "../../components/DriveMenu";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { BackButton } from "../../components/BackButton";
import { PAGE_KEYS } from "../../components/shortcuts";
import { Truncate } from "../../components/Truncate";
import { useThumbnails } from "../../components/useThumbnails";
import type { ThumbnailPort } from "../../components/useThumbnails";
import { formatByteSize } from "../../domain/format";
import type { DuplicateCategory, DuplicateEntry, DuplicateGroup, DuplicateScope, DuplicatesPort, DuplicatesResult } from "../../domain/duplicates";
import { buildKeepFolderContext, defaultKeepRules, type KeepRule } from "../../domain/keepRules";
import { resolveGroupChoice, toggleCopy, toggleGroupBox, type GroupChoiceState, type ManualChoice } from "../../domain/keepPolicy";
import { sameDuplicateScope, useDuplicates } from "./hooks/useDuplicates";
import { useDuplicateCleanup } from "./hooks/useDuplicateCleanup";
import { GroupCard } from "./components/GroupCard";
import { DuplicatesToolbar } from "./components/DuplicatesToolbar";
import { MIN_SIZE_OPTIONS } from "./components/duplicatesFilterOptions";
import { CleanupDialog } from "./components/CleanupDialog";
import { KeepRulesDialog } from "./components/KeepRulesDialog";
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

export function DuplicatesView({ port, drivePort, sessionId, scope, openToken = 0, active = true, onBack, onOpenFolder, onContentRevision }: {
  port: DuplicatesPort; drivePort: DuplicateDrivePort; sessionId: string; scope: DuplicateScope; openToken?: number; active?: boolean; onBack: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void; onContentRevision: () => void;
}) {
  const initialFolderScopeRef = useRef<DuplicateScope | null>(scope.kind === "folder" ? scope : null);
  const compact = useCompactViewport();
  const [category, setCategory] = useState<DuplicateCategory | "">("");
  const [minSize, setMinSize] = useState(1_048_576);
  const [viewScope, setViewScope] = useState(scope);
  const [rulesOpen, setRulesOpen] = useState(false);
  const [rulesSaveError, setRulesSaveError] = useState<string | null>(null);
  const [manualChoices, setManualChoices] = useState<Record<string, ManualChoice>>({});
  const [skippedGroups, setSkippedGroups] = useState<ReadonlySet<string>>(() => new Set());
  const [visibleLimit, setVisibleLimit] = useState(PAGE_STEP);
  const [singleGroupTarget, setSingleGroupTarget] = useState<{ ids: string[]; bytes: number; memberships: number; keepNoneGroups: number } | null>(null);
  const [skippedOpen, setSkippedOpen] = useState(false);
  const skippedListId = useId();

  const categoryList = useMemo(() => category ? [category] : [], [category]);
  const query = useDuplicates(port, sessionId, viewScope, categoryList, minSize);
  const groups = useMemo(() => query.result?.groups ?? EMPTY_GROUPS, [query.result]);
  const rules = useMemo(() => query.rules ?? defaultKeepRules(), [query.rules]);
  const folderContext = useMemo(
    () => buildKeepFolderContext(query.result?.folders ?? []),
    [query.result?.folders],
  );

  const keepPlanByGroup = useMemo(() => new Map(groups.map((group) => {
    const key = duplicateGroupKey(group);
    const state: GroupChoiceState = { manual: manualChoices[key], leftOut: skippedGroups.has(key) };
    return [key, resolveGroupChoice(group.entries, state, rules, folderContext)] as const;
  })), [folderContext, groups, manualChoices, rules, skippedGroups]);

  const keepIds = useMemo(() => new Set([...keepPlanByGroup.values()].flatMap((plan) => plan.keepIds)), [keepPlanByGroup]);

  const deleteIds = useMemo(() => {
    const ids: string[] = [];
    for (const group of groups) {
      const key = duplicateGroupKey(group);
      ids.push(...(keepPlanByGroup.get(key)?.deleteIds ?? []));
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
    () => groups.reduce((count, group) => {
      const plan = keepPlanByGroup.get(duplicateGroupKey(group));
      if (!plan || plan.keepIds.length === 0) return count;
      return count + group.entries.reduce((n, entry) => n + (deleteIdSet.has(entry.id) && entry.inCollections > 0 ? 1 : 0), 0);
    }, 0),
    [deleteIdSet, groups, keepPlanByGroup],
  );
  const keepNoneGroups = useMemo(
    () => groups.reduce((count, group) => {
      const plan = keepPlanByGroup.get(duplicateGroupKey(group));
      return count + (plan && plan.deleteIds.length > 0 && plan.keepIds.length === 0 ? 1 : 0);
    }, 0),
    [groups, keepPlanByGroup],
  );

  const beforeCleanupRef = useRef<DuplicatesResult | null>(null);
  const cleanup = useDuplicateCleanup(
    port,
    sessionId,
    () => { onContentRevision(); query.reload(); },
    active,
    (_restored, missing) => {
      onContentRevision();
      const saved = beforeCleanupRef.current;
      if (missing.size === 0) beforeCleanupRef.current = null;
      if (saved) {
        const restoredGroups = saved.groups
          .map((group) => ({ ...group, entries: group.entries.filter((entry) => !missing.has(entry.id)) }))
          .filter((group) => group.entries.length >= 2);
        query.restoreResult({ ...saved, groups: restoredGroups });
      }
    },
  );
  const lastOpenTokenRef = useRef(openToken);
  useEffect(() => {
    if (openToken === lastOpenTokenRef.current) return;
    lastOpenTokenRef.current = openToken;
    initialFolderScopeRef.current = scope.kind === "folder" ? scope : null;
    if (!sameDuplicateScope(viewScope, scope)) {
      beforeCleanupRef.current = null;
      setViewScope(scope);
      setVisibleLimit(PAGE_STEP);
    } else if (!query.loading) {
      query.reload();
    }
  }, [openToken, query.loading, query.reload, scope, viewScope]);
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

  const groupChoiceState = (key: string): GroupChoiceState => ({
    manual: manualChoices[key],
    leftOut: skippedGroups.has(key),
  });
  const applyGroupChoice = (key: string, next: GroupChoiceState) => {
    setManualChoices((prev) => {
      const updated = { ...prev };
      if (next.manual?.trashIds.length) updated[key] = { trashIds: [...next.manual.trashIds], keepNone: next.manual.keepNone };
      else delete updated[key];
      return updated;
    });
    setSkippedGroups((current) => {
      const updated = new Set(current);
      if (next.leftOut) updated.add(key);
      else updated.delete(key);
      return updated;
    });
  };

  const handleToggleKeep = (group: DuplicateGroup, entryId: string) => {
    const key = duplicateGroupKey(group);
    const next = toggleCopy(group.entries, groupChoiceState(key), entryId, rules, folderContext);
    applyGroupChoice(key, next);
  };

  const handleToggleGroup = (group: DuplicateGroup, checked: boolean) => {
    const key = duplicateGroupKey(group);
    const next = toggleGroupBox(group.entries, groupChoiceState(key), checked);
    applyGroupChoice(key, next);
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
  const confirmCount = singleGroupTarget ? singleGroupTarget.ids.length : deleteIds.length;
  const confirmBytes = singleGroupTarget ? singleGroupTarget.bytes : deleteBytes;
  const confirmMemberships = singleGroupTarget ? singleGroupTarget.memberships : memberships;
  const confirmKeepNoneGroups = singleGroupTarget ? singleGroupTarget.keepNoneGroups : keepNoneGroups;

  const saveRules = (next: KeepRule[]) => {
    setRulesOpen(false);
    setRulesSaveError(null);
    void query.saveRules(next).then((saved) => {
      if (saved === false) setRulesSaveError(t.rulesSaveFailed);
    });
  };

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
        pinned
        title={t.title}
        leading={
          <BackButton label={t.back} onClick={onBack} />
        }
        meta={scopeLabel}
        tools={
          <div className="mp-duplicates-header-actions">
            {groups.length > 1 ? (
              <SelectAllButton ids={groupKeys} selectedIds={includedKeys} onChange={includeGroups}
                label={(all) => (all ? t.clearAllGroups : t.selectAllGroups)} />
            ) : null}
            {query.loading && query.result ? (
              <Button variant="secondary" size="sm" onClick={query.stop}>
                {t.stopSearch}
              </Button>
            ) : (
              <IconButton size="sm" label={t.rescan} shortcut={PAGE_KEYS.refresh} className="mp-glass mp-lit mp-press" disabled={query.loading} onClick={query.reload}>
                <Icon name="refresh" size={15} />
              </IconButton>
            )}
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
                ]}
                menuExtra={(close) => (
                  <>
                    <DriveMenuSeparator />
                    <div className="mp-sort-heading">{t.keepRulesLabel}</div>
                    <MenuItem disabled={query.rules === null} onClick={() => {
                      close(true);
                      setRulesOpen(true);
                    }}>
                      {t.keepRulesCount(rules.length)}
                    </MenuItem>
                  </>
                )}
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
              onScope={(next) => { beforeCleanupRef.current = null; setViewScope(next); setVisibleLimit(PAGE_STEP); }}
              minSize={minSize}
              onMinSize={(next) => { setMinSize(next); setVisibleLimit(PAGE_STEP); }}
              ruleCount={rules.length}
              rulesLoading={query.rules === null}
              onEditRules={() => setRulesOpen(true)}
            />
          </div>
        }
      />

      <div className="mp-duplicates-canvas">
      {coverage && coverage.filesWithHash < coverage.files ? (
        <InlineNotice tone="warning" message={t.missingFingerprint(coverage.files - coverage.filesWithHash)} />
      ) : null}
      {coverage?.building ? <InlineNotice tone="warning" message={t.indexUpdating} /> : null}
      {rulesSaveError ? <InlineNotice tone="error" message={rulesSaveError} /> : null}

      {/* UI-48: a count only beside groups; before the answer or after a failure 共 0 组 would be a claim. */}
      {groups.length > 0 ? (
        <p className="mp-duplicates-summary">
          {t.summary(groups.length, formatByteSize(groups.reduce((sum, group) => sum + group.sizeBytes * Math.max(0, group.entries.length - 1), 0), "file", "", { compact: true }))}
        </p>
      ) : null}

      {query.loading && !query.result ? (
        <LoadingState delayMs={0} label={t.searching} showLabel
          action={<Button variant="secondary" size="sm" onClick={query.stop}>{t.stop}</Button>} />
      ) : null}
      {query.error ? (query.result ? (
        <ErrorState variant="inline" title={t.findFailed} description={query.error}
          retryLabel={t.retry} onRetry={query.reload} retrying={query.loading} />
      ) : (
        <ErrorState title={query.error} description={t.findFailedDescription}
          retryLabel={t.retry} onRetry={query.reload} retrying={query.loading} />
      )) : null}
      {!query.loading && query.stopped && !query.result && !query.error ? (
        <EmptyState
          icon="search"
          title={t.searchStopped}
          description={t.stoppedDescription}
          action={<Button variant="primary" size="sm" onClick={query.reload}>{t.searchAgain}</Button>}
        />
      ) : null}
      {!query.loading && query.result && groups.length === 0 ? (
        <EmptyState icon="search" title={t.emptyTitle} description={t.emptyDescription} />
      ) : null}

      {groups.length ? (
        <div className="mp-duplicates-list">
          {visibleGroups.map((group) => {
            const key = duplicateGroupKey(group);
            const plan = keepPlanByGroup.get(key);
            const deleteSet = new Set(plan?.deleteIds ?? []);
            const groupDeleteEntries = group.entries.filter((entry) => deleteSet.has(entry.id));
            return (
              <GroupCard
                key={key}
                group={group}
                included={!skippedGroups.has(key)}
                deleteIds={deleteSet}
                reasons={plan?.reasons}
                boxState={plan?.boxState ?? "unchecked"}
                thumbnailUrl={coverUrl(group.entries[0]?.id ?? "")}
                pending={cleanup.pending}
                onToggleInclude={(checked) => handleToggleGroup(group, checked)}
                onToggleCopy={(id) => handleToggleKeep(group, id)}
                onCleanGroup={() => {
                  const groupKeepNone = Boolean(plan && plan.deleteIds.length > 0 && plan.keepIds.length === 0);
                  setSingleGroupTarget({
                    ids: groupDeleteEntries.map((entry) => entry.id),
                    bytes: groupDeleteEntries.length * group.sizeBytes,
                    memberships: groupKeepNone ? 0 : groupDeleteEntries.filter((entry) => entry.inCollections > 0).length,
                    keepNoneGroups: groupKeepNone ? 1 : 0,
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
                  <Button variant="secondary" size="sm" pending={cleanup.pending} onClick={() => {
                    if (!cleanup.notice?.succeeded.length) beforeCleanupRef.current = query.result;
                    void cleanup.cleanup(groups, keepIds, cleanup.notice!.retryIds);
                  }}>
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
          icon: <Icon name="trash" />,
          label: t.moveToTrash,
          tone: "danger",
          disabled: cleanup.pending || deleteIds.length === 0,
          onSelect: () => { setSingleGroupTarget(null); cleanup.setConfirmation(true); },
        }]}
      />
      </div>

      <CleanupDialog
        open={cleanup.confirmation}
        count={confirmCount}
        bytes={confirmBytes}
        membershipCount={confirmMemberships}
        keepNoneGroups={confirmKeepNoneGroups}
        confirmDisabled={confirmCount === 0}
        onCancel={() => { setSingleGroupTarget(null); cleanup.setConfirmation(false); }}
        onConfirm={() => {
          const targetIds = singleGroupTarget ? singleGroupTarget.ids : deleteIds;
          setSingleGroupTarget(null);
          if (!cleanup.notice?.succeeded.length) beforeCleanupRef.current = query.result;
          void cleanup.cleanup(groups, keepIds, targetIds);
        }}
      />

      <KeepRulesDialog
        open={rulesOpen}
        rules={rules}
        sessionId={sessionId}
        listFolders={drivePort.listFolders}
        onCancel={() => setRulesOpen(false)}
        onSave={saveRules}
      />
      {pageMenu}
    </section>
  );
}
