import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  BackButton,
  Button,
  EmptyState,
  ErrorState,
  FilterChip,
  FilterChips,
  Icon,
  InlineNotice,
  PageHeader,
  TaskSummaryCard,
} from "../../../components";
import { usePagePanel } from "../../../components/page";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { formatCount } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { buildUploadPaceNote, formatUploadEta, usePaceCountdown } from "../components/uploadPaceNote";
import { formatBytes } from "../state/format";
import {
  canResumeFolderJob,
  folderJobProgressFraction,
  isFolderJobActive,
  isFolderJobFailed,
  isFolderJobHardStopped,
  type UploadFolderFileFilter,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadPace,
} from "../state/folderJobs";
import type { TransferPortError } from "../state/types";
import { FolderFilePlaceholderRow, FolderFileRow } from "./FolderFileRow";
import { useFolderFiles } from "./useFolderFiles";
import "./folderFiles.css";

const labels = zhCN.uploads;
const ROW_HEIGHT = 56;
const WINDOW_STEP = 20;
const MIN_WINDOW_LIMIT = 40;
const MAX_WINDOW_LIMIT = 200;

function steppedWindowRange(startIndex: number, endIndex: number): { start: number; limit: number } {
  if (endIndex < 0) {
    return { start: 0, limit: MIN_WINDOW_LIMIT };
  }
  const start = Math.floor(Math.max(0, startIndex) / WINDOW_STEP) * WINDOW_STEP;
  const needed = endIndex - start + 1;
  const rounded = Math.ceil(needed / WINDOW_STEP) * WINDOW_STEP;
  const limit = Math.max(MIN_WINDOW_LIMIT, Math.min(MAX_WINDOW_LIMIT, rounded));
  return { start, limit };
}
const systemNow = () => new Date();

export interface FolderFilesPageProps {
  sessionId: string;
  job: UploadFolderJob;
  pace: UploadPace;
  canRun: boolean;
  filter: UploadFolderFileFilter;
  initialScrollTop?: number;
  folderJobsPort?: UploadFolderJobsPort;
  onFilterChange: (filter: UploadFolderFileFilter) => void;
  onScrollTopChange?: (scrollTop: number) => void;
  onBack: () => void;
  onPause: (jobId: string) => void;
  onResume: (jobId: string) => void;
  onRetryFailed: (jobId: string) => void;
  onOpenFolder?: (job: UploadFolderJob) => void;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  now?: () => Date;
}

const FILTER_ORDER: readonly UploadFolderFileFilter[] = ["all", "sending", "waiting", "done", "failed"];

// reuse-ignore: LC-106 transfer folder-files page with summary card and filter chips; distinct from cloud FileList
export function FolderFilesPage({
  sessionId,
  job,
  pace,
  canRun,
  filter,
  initialScrollTop = 0,
  folderJobsPort,
  onFilterChange,
  onScrollTopChange,
  onBack,
  onPause,
  onResume,
  onRetryFailed,
  onOpenFolder,
  onSessionChanged,
  now = systemNow,
}: FolderFilesPageProps) {
  const pageRef = useRef<HTMLDivElement>(null);
  const listContainerRef = useRef<HTMLDivElement>(null);
  const listBodyRef = useRef<HTMLDivElement>(null);
  const itemRefs = useRef(new Map<string, HTMLElement>());
  const nowMs = usePaceCountdown(pace, now);

  // Restore scroll place (including 0) before the first paint when opening or returning from another page.
  const scrollRestoredRef = useRef(false);
  useLayoutEffect(() => {
    if (scrollRestoredRef.current) return;
    scrollRestoredRef.current = true;
    const scroller = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroller) scroller.scrollTop = initialScrollTop;
  }, [initialScrollTop]);

  // Track scroll place in the kept view state above TransfersPage.
  useEffect(() => {
    const scroller = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroller || !onScrollTopChange) return;
    const handleScroll = () => onScrollTopChange(Math.max(0, scroller.scrollTop));
    scroller.addEventListener("scroll", handleScroll, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", handleScroll);
    };
  }, [onScrollTopChange]);

  // Mouse back button (button 3) returns to the list just like Alt+Left.
  useEffect(() => {
    const onMouseUp = (event: MouseEvent) => {
      if (event.button === 3) {
        event.preventDefault();
        onBack();
      }
    };
    window.addEventListener("mouseup", onMouseUp);
    return () => window.removeEventListener("mouseup", onMouseUp);
  }, [onBack]);

  const pageMenu = usePagePanel({
    page: pageRef,
    menuLabel: zhCN.transfers.blankMenuLabel,
    onBack,
    commands: [],
  });

  const [windowRange, setWindowRange] = useState<{ start: number; limit: number }>({
    start: 0,
    limit: MIN_WINDOW_LIMIT,
  });

  const files = useFolderFiles({
    sessionId,
    job,
    filter,
    offset: windowRange.start,
    limit: windowRange.limit,
    folderJobsPort,
    onSessionChanged,
  });

  const effectiveTotal = files.total;

  const virtual = useVirtualRows({
    itemCount: effectiveTotal,
    active: true,
    viewMode: "list",
    containerRef: listContainerRef,
    listBodyRef,
    rowHeight: ROW_HEIGHT,
  });

  const startIndex = effectiveTotal === 0 ? 0 : Math.max(0, virtual.startIndex);
  const endIndex = effectiveTotal === 0 ? -1 : Math.min(effectiveTotal - 1, virtual.endIndex);

  useEffect(() => {
    const next = steppedWindowRange(startIndex, endIndex);
    setWindowRange((prev) =>
      prev.start === next.start && prev.limit === next.limit
        ? prev
        : next,
    );
  }, [startIndex, endIndex]);

  const handleChipSelect = (next: UploadFolderFileFilter) => {
    if (next === filter) return;
    onScrollTopChange?.(0);
    const scroller = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroller) scroller.scrollTop = 0;
    onFilterChange(next);
  };

  const handleArrowNav = useCallback((currentId: string, direction: "next" | "prev") => {
    const keys = [...itemRefs.current.keys()];
    const idx = keys.indexOf(currentId);
    if (idx < 0) return;
    const nextKey = keys[direction === "next" ? idx + 1 : idx - 1];
    if (nextKey) itemRefs.current.get(nextKey)?.focus();
  }, []);

  const chipCount = (chip: UploadFolderFileFilter): number => {
    if (chip === "all") {
      return files.counts.sending + files.counts.waiting + files.counts.done + files.counts.failed;
    }
    return files.counts[chip];
  };

  const chipLabel = (chip: UploadFolderFileFilter): string => {
    const countText = formatCount(chipCount(chip));
    switch (chip) {
      case "all": return labels.all;
      case "sending": return `${labels.fileFilterSending} ${countText}`;
      case "waiting": return `${labels.fileFilterWaiting} ${countText}`;
      case "done": return `${labels.fileFilterDone} ${countText}`;
      case "failed": return `${labels.fileFilterFailed} ${countText}`;
    }
  };

  const allDoneClean = job.state === "done" && job.filesFailed === 0;
  const summaryTitle = job.state === "done"
    ? labels.folderFilesDoneTitle(
        formatCount(job.filesDone),
        job.filesFailed > 0 ? formatCount(job.filesFailed) : null,
      )
    : labels.folderFilesCountTitle(
        formatCount(job.filesDone),
        job.filesTotal !== null ? formatCount(job.filesTotal) : null,
      );
  const progressFraction = folderJobProgressFraction(job);
  const speedText = pace.state === "open" && job.speedBps > 0 ? `${formatBytes(job.speedBps)}/s` : null;
  const bytesLeft = job.bytesTotal === null ? 0 : job.bytesTotal - job.bytesDone;
  const eta = speedText ? formatUploadEta(Math.ceil(bytesLeft / job.speedBps)) : null;
  const metaText = speedText ? [speedText, eta].filter(Boolean).join(" · ") : job.targetLabel;

  const paceNote = buildUploadPaceNote({
    pace,
    filesDone: job.filesDone,
    canRun,
    nowMs,
    onResume: () => onResume(job.jobId),
  });

  const summaryActions = (() => {
    if (allDoneClean && onOpenFolder) {
      return (
        <Button variant="secondary" size="sm" onClick={() => onOpenFolder(job)}>
          <Icon name="folder-open" size={14} />
          <span>{labels.openFolder}</span>
        </Button>
      );
    }
    if (isFolderJobActive(job) && !isFolderJobHardStopped(pace)) {
      return (
        <Button variant="secondary" size="sm" onClick={() => onPause(job.jobId)}>
          <Icon name="pause" size={14} />
          <span>{zhCN.transfers.pause}</span>
        </Button>
      );
    }
    if (canResumeFolderJob(job, pace) && canRun) {
      return (
        <Button variant="secondary" size="sm" onClick={() => onResume(job.jobId)}>
          <Icon name="play" size={14} />
          <span>{zhCN.transfers.resume}</span>
        </Button>
      );
    }
    if (isFolderJobFailed(job) && canRun && job.filesFailed > 0) {
      return (
        <Button variant="secondary" size="sm" onClick={() => onRetryFailed(job.jobId)}>
          <Icon name="retry" size={14} />
          <span>{zhCN.transfers.retry}</span>
        </Button>
      );
    }
    return null;
  })();

  const visibleIndices: number[] = [];
  for (let idx = startIndex; idx <= endIndex; idx += 1) {
    visibleIndices.push(idx);
  }

  return (
    <div ref={pageRef} className="mp-folder-files-page mp-page">
      <PageHeader
        pinned
        title={job.name}
        leading={<BackButton label={labels.backToList} onClick={onBack} />}
        filters={(
          <FilterChips ariaLabel={labels.fileFilterGroupLabel}>
            {FILTER_ORDER.map((chip) => {
              const count = chipCount(chip);
              const disabled = chip !== "all" && count === 0 && filter !== chip;
              return (
                <FilterChip
                  key={chip}
                  selected={filter === chip}
                  disabled={disabled}
                  className="mp-press"
                  onClick={() => handleChipSelect(chip)}
                >
                  {chipLabel(chip)}
                </FilterChip>
              );
            })}
          </FilterChips>
        )}
      />

      <div className="mp-page-canvas mp-folder-files-canvas">
        <TaskSummaryCard
          ariaLabel={labels.fileSummaryAria}
          title={summaryTitle}
          icon={allDoneClean ? <Icon name="check" size={16} className="mp-task-check" /> : undefined}
          meta={metaText}
          progress={allDoneClean ? undefined : { value: progressFraction, label: job.name }}
          actions={summaryActions}
          note={paceNote}
        />

        {!files.sourceReadable ? (
          <InlineNotice tone="warning" message={labels.sourceUnreadableNote} />
        ) : null}

        {files.error ? (
          <ErrorState
            variant="inline"
            title={files.error}
            description={files.error}
            retryLabel={zhCN.transfers.retry}
            onRetry={files.retry}
          />
        ) : null}

        {effectiveTotal === 0 && files.hasAnswered && !files.error ? (
          <EmptyState icon="doc" title={labels.fileFilterEmpty} description="" />
        ) : (
          <div ref={listContainerRef} className="mp-task-list mp-glass-panel">
            <div
              ref={listBodyRef}
              role="list"
              aria-label={labels.fileListAria(job.name)}
              style={virtual.spacerStyle}
            >
              {visibleIndices.map((index) => {
                const item = files.itemsByIndex.get(index);
                if (!item) {
                  return <FolderFilePlaceholderRow key={`placeholder:${index}`} />;
                }
                return (
                  <FolderFileRow
                    key={item.path}
                    item={item}
                    jobState={job.state}
                    onArrowNav={handleArrowNav}
                    itemRef={(el) => {
                      if (el) itemRefs.current.set(item.path, el);
                      else itemRefs.current.delete(item.path);
                    }}
                  />
                );
              })}
            </div>
          </div>
        )}
      </div>
      {pageMenu}
    </div>
  );
}
