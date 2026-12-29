import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { createPortal, flushSync } from "react-dom";
import { ActionButton, Icon } from "../../components";
import { isReducedMotionActive } from "../../components/motion";
import { transferActiveCount, type QueueSummary, type QueueSectionSummary, type QueueSummaryItem, type ScrapeSection } from "../../domain/queues";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { BubblePanel, rowKey } from "./components/BubblePanel";
import { BubbleConfirm, type BubbleConfirmValues } from "./components/BubbleConfirm";
import { bubbleHiddenFoldersForTab, bubbleRowsForTab } from "./state/tabData";
import {
  BALL,
  DRAG_THRESHOLD,
  LEAVE_DELAY,
  MARGIN,
  PANEL_HEIGHT,
  PANEL_WIDTH,
  shownTabs,
  type BubbleCloudPort,
  type BubbleFolderJobsPort,
  type BubbleTransferPort,
  type FailedKind,
  type Insets,
  type Tab,
} from "./state/types";

const labels = zhCN.bubble;

function currentTab(tab: Tab, hasScrape: boolean): Tab {
  switch (tab) {
    case "download":
    case "upload":
    case "cloud":
    case "completed":
      return tab;
    case "scrape":
      return hasScrape ? "scrape" : "completed";
    default: {
      const exhaustive: never = tab;
      return exhaustive;
    }
  }
}

export interface FloatingBubbleProps {
  sessionId: string;
  summary: QueueSummary | null;
  scrape?: ScrapeSection;
  onScrapeAction?: (action: ScrapeSection["action"]) => void;
  /** BUB-2c/2d: the ports the bubble acts through; absent means read-only. */
  cloudPort?: BubbleCloudPort;
  transferPort?: BubbleTransferPort;
  folderJobsPort?: BubbleFolderJobsPort;
  canRemoveCloud?: boolean;
  onOpenCreate: (origin: HTMLElement | null) => void;
  onOpenFull: (tab: Tab) => void;
  onOpenFailed: (kind: FailedKind) => void;
  /** BUB-2c/2d: the app refreshes its listings after a bubble mutation. */
  onChanged?: () => void;
  /** LC-38: a rolled-back removal reports its error in the page. */
  onError?: (message: string) => void;
  onDeletePending?: (requestIds: string[]) => void;
}

function clampInsets(next: Insets, width: number, height: number, box: number): Insets {
  const maxRight = Math.max(MARGIN, width - box - MARGIN);
  const maxBottom = Math.max(MARGIN, height - box - MARGIN);
  return {
    right: Math.min(Math.max(MARGIN, next.right), maxRight),
    bottom: Math.min(Math.max(MARGIN, next.bottom), maxBottom),
  };
}

export function selectionBarTop(): number | null {
  // Only a visible, laid-out bar can push the ball up. A bar left in a hidden page (display:none)
  // reports top 0, which used to fling the ball onto the top bar (bug B-1, archive preview).
  // Hidden bars can precede the visible one in DOM order, so inspect every open bar.
  for (const bar of document.querySelectorAll<HTMLElement>('.mp-selection-bar[data-open="true"]')) {
    const rect = bar.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) return rect.top;
  }
  return null;
}

interface ConfirmRequest {
  mode: "delete" | "clear";
  rows: QueueSummaryItem[];
}

export function FloatingBubble({
  sessionId, summary, scrape, onScrapeAction, cloudPort, transferPort, folderJobsPort, canRemoveCloud = false,
  onOpenCreate, onOpenFull, onOpenFailed, onChanged, onError, onDeletePending,
}: FloatingBubbleProps) {
  const current = summary && summary.sessionId === sessionId ? summary : null;
  const rawCloud = current?.cloud;
  const rawUpload = current?.upload;
  const rawDownload = current?.download;
  const rawCompletedRows = current?.completedRows ?? [];

  const [viewport, setViewport] = useState(() => ({
    width: typeof window === "undefined" ? 1440 : window.innerWidth,
    height: typeof window === "undefined" ? 900 : window.innerHeight,
  }));
  const [insets, setInsets] = useState<Insets>({ right: 36, bottom: 20 });
  const [open, setOpen] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [tab, setTab] = useState<Tab>("cloud");
  const activeTab: Tab = currentTab(tab, Boolean(scrape));
  // BUB-3: an open confirmation pins the panel; selection no longer exists.
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  // LC-38 (UX-01): rows hidden optimistically after a confirmed removal; a failure reveals them again.
  const [hiddenKeys, setHiddenKeys] = useState<Set<string>>(() => new Set());
  const liveKeys = useMemo(() => new Set([
    ...(rawCloud?.recent ?? []), ...(rawUpload?.recent ?? []), ...(rawDownload?.recent ?? []), ...rawCompletedRows,
  ].map((item) => rowKey(item.source, item.taskId))), [rawCloud, rawUpload, rawDownload, rawCompletedRows]);
  useEffect(() => {
    setHiddenKeys((previous) => {
      const next = new Set([...previous].filter((key) => liveKeys.has(key)));
      return next.size === previous.size ? previous : next;
    });
  }, [liveKeys]);
  const stripSection = (section: QueueSectionSummary | undefined, source: "cloud" | "upload" | "download") => {
    if (!section) return section;
    // The finished rows of every queue are in completedRows; each hidden row leaves the count of its own state.
    const hidden = new Map([...section.recent, ...rawCompletedRows]
      .filter((item) => item.source === source && hiddenKeys.has(rowKey(source, item.taskId)))
      .map((item) => [item.taskId, item.state]));
    if (hidden.size === 0) return section;
    const without = (count: number, ...states: string[]) =>
      Math.max(0, count - [...hidden.values()].filter((state) => states.includes(state)).length);
    return {
      ...section,
      recent: section.recent.filter((item) => !hidden.has(item.taskId)),
      activeCount: without(section.activeCount, "preparing", "queued", "running", "pausing", "paused"),
      failedCount: without(section.failedCount, "failed", "notAdded"),
      completedCount: without(section.completedCount, "completed"),
      unresolvedCount: without(section.unresolvedCount ?? 0, "outcome_unknown"),
    };
  };
  const cloud = stripSection(rawCloud, "cloud");
  const upload = stripSection(rawUpload, "upload");
  const download = stripSection(rawDownload, "download");
  const completedRows = rawCompletedRows.filter((item) => !hiddenKeys.has(rowKey(item.source, item.taskId)));
  const uploadHiddenFolders = upload?.hiddenFolderCount ?? 0;
  const completedHiddenFolders = current?.completedHiddenFolderCount ?? 0;
  // UX-01: the rows that were taken off here count no longer, before the summary says so.
  const activeTotal = transferActiveCount(current && { ...current, cloud, upload, download }, scrape?.activeCount);
  const box = activeTotal > 0 ? 64 : BALL;
  const ballRef = useRef<HTMLButtonElement>(null);
  const drag = useRef<{
    startX: number;
    startY: number;
    startRight: number;
    startBottom: number;
    active: boolean;
    pointerId: number;
  } | null>(null);
  const hoverTimer = useRef<number | null>(null);
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const effectiveBottom = insets.bottom;
  const dragged = insets.right !== 36 || insets.bottom !== 20;
  const reducedMotion = isReducedMotionActive();
  const availableTabs = shownTabs(Boolean(scrape));

  useEffect(() => {
    setTab((previous) => currentTab(previous, Boolean(scrape)));
  }, [scrape]);

  useEffect(() => {
    const updateViewport = () => {
      const width = window.innerWidth;
      const height = window.innerHeight;
      setViewport({ width, height });
      setInsets((prev) => clampInsets(prev, width, height, box));
    };
    updateViewport();
    window.addEventListener("resize", updateViewport);
    const resolution = typeof window.matchMedia === "function"
      ? window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`)
      : null;
    resolution?.addEventListener?.("change", updateViewport);
    return () => {
      window.removeEventListener("resize", updateViewport);
      resolution?.removeEventListener?.("change", updateViewport);
    };
  }, [box]);

  useEffect(() => {
    setInsets((prev) => clampInsets(prev, viewport.width, viewport.height, box));
  }, [box, viewport.width, viewport.height]);

  useEffect(() => () => {
    if (hoverTimer.current !== null) window.clearTimeout(hoverTimer.current);
  }, []);

  const tabData = {
    cloud,
    upload,
    download,
    completedRows,
    completedHiddenFolderCount: completedHiddenFolders,
  };
  const rowsForTab = (item: Tab): QueueSummaryItem[] => bubbleRowsForTab(item, tabData);
  const hiddenFoldersForTab = (item: Tab): number => bubbleHiddenFoldersForTab(item, tabData);

  const pickDefaultTab = (previous: Tab): Tab => {
    if ((download?.activeCount ?? 0) > 0) return "download";
    if ((upload?.activeCount ?? 0) > 0) return "upload";
    if ((cloud?.activeCount ?? 0) > 0) return "cloud";
    if (scrape) return "scrape";
    if (completedRows.length > 0) return "completed";
    switch (previous) {
      case "download": return "download";
      case "upload": return "upload";
      case "cloud": return "cloud";
      case "scrape": return "completed";
      case "completed": return "completed";
      default: {
        const exhaustive: never = previous;
        return exhaustive;
      }
    }
  };

  // BUB-3-01: on each closed → open transition pick the first queue with active work.
  const openPanel = () => {
    // Only the closed → open transition chooses a default tab; a focus move
    // inside an already-open panel must never undo the user's tab choice.
    if (open) return;
    setTab((previous) => pickDefaultTab(previous));
    setOpen(true);
  };

  const cancelHoverTimer = () => {
    if (hoverTimer.current !== null) {
      window.clearTimeout(hoverTimer.current);
      hoverTimer.current = null;
    }
  };

  // BUB-3: an open confirmation pins the panel so the pointer can travel to it.
  const pinned = confirm !== null;
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;

  const scheduleClose = () => {
    cancelHoverTimer();
    if (pinnedRef.current) return;
    hoverTimer.current = window.setTimeout(() => {
      setOpen(false);
      setDismissed(false);
    }, LEAVE_DELAY);
  };

  const closePanel = (refocus: boolean) => {
    setConfirm(null);
    setOpen(false);
    setDismissed(true);
    if (refocus) ballRef.current?.focus({ preventScroll: true });
  };

  // The rows the active tab shows; remove/clear actions are always tab-scoped.
  const tabRows: QueueSummaryItem[] = rowsForTab(activeTab);

  const changeTab = useCallback((next: Tab) => {
    setConfirm(null);
    setTab(next);
  }, []);

  /** BUB-3-03: cloud rows go through the task ports, download rows through the
   *  transfer record port with the user's local-file choice, and upload rows
   *  never delete source files (TRF-D04). */
  const submittedConfirmRef = useRef<ConfirmRequest | null>(null);
  const inFlightKeysRef = useRef(new Map<number, string[]>());
  const mutationSeqRef = useRef(0);
  const runMutation = useCallback(async (request: ConfirmRequest, values: BubbleConfirmValues) => {
    if (submittedConfirmRef.current === request) return;
    const { mode } = request;
    // Clearing the finished list never ends a folder that can still be continued.
    let rows: QueueSummaryItem[];
    switch (activeTab) {
      case "completed":
        rows = mode === "clear" ? request.rows.filter((row) => row.folderDone !== false) : request.rows;
        break;
      case "download":
      case "upload":
      case "cloud":
        rows = request.rows;
        break;
      case "scrape":
        setConfirm(null);
        return;
      default: {
        const exhaustive: never = activeTab;
        return exhaustive;
      }
    }
    const mutationTab = activeTab as Tab;
    const { deleteLocalFiles, deleteCloudFiles } = values;
    const keys = rows.map((row) => rowKey(row.source, row.taskId));
    const batchId = ++mutationSeqRef.current;
    // LC-38 (UX-01): rows leave and the card closes in the frame that accepts it.
    submittedConfirmRef.current = request;
    inFlightKeysRef.current.set(batchId, keys);
    setConfirm(null);
    if (keys.length > 0) setHiddenKeys((previous) => new Set([...previous, ...keys]));
    try {
      if (mode === "clear") {
        switch (mutationTab) {
          case "cloud":
            if (cloudPort?.clearTasks) {
              await cloudPort.clearTasks({
                expectedSessionId: sessionId, scope: "active", deleteFiles: deleteCloudFiles,
              });
            }
            break;
          case "completed": {
            if (cloudPort?.clearTasks) {
              await cloudPort.clearTasks({
                expectedSessionId: sessionId, scope: "completed", deleteFiles: deleteCloudFiles,
              });
            }
            const pendingIds = [...new Set(rows.map((row) => row.pendingRequestId).filter((id): id is string => Boolean(id)))];
            if (pendingIds.length) onDeletePending?.(pendingIds);
            const downloadIds = rows.filter((row) => row.source === "download" && !row.pendingRequestId).map((row) => row.taskId);
            const uploadIds = rows.filter((row) => row.source === "upload" && !row.isFolder).map((row) => row.taskId);
            const folderJobIds = rows.filter((row) => row.source === "upload" && row.isFolder)
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            if (transferPort) {
              if (downloadIds.length > 0) {
                await transferPort.removeRecords({
                  transferIds: downloadIds, deleteLocalFiles, expectedSessionId: sessionId,
                });
              }
              if (uploadIds.length > 0) {
                await transferPort.removeRecords({
                  transferIds: uploadIds, deleteLocalFiles: false, expectedSessionId: sessionId,
                });
              }
            }
            // An empty list takes only folders without failed files, so the rows in sight go by their ids.
            const removals = [folderJobIds, ...(completedHiddenFolders > 0 ? [[]] : [])]
              .filter((jobIds, index) => index > 0 || jobIds.length > 0);
            for (const jobIds of folderJobsPort ? removals : []) {
              await folderJobsPort?.controlUploadFolders({ expectedSessionId: sessionId, jobIds, action: "remove" });
            }
            break;
          }
          case "download": {
            const pendingIds = [...new Set(rows.map((row) => row.pendingRequestId).filter((id): id is string => Boolean(id)))];
            if (pendingIds.length) onDeletePending?.(pendingIds);
            const ids = rows.filter((row) => !row.pendingRequestId && !row.isFolder).map((row) => row.taskId);
            const folderJobIds = rows.filter((row) => row.isFolder)
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            if (ids.length > 0 && transferPort) {
              await transferPort.removeRecords({
                transferIds: ids, deleteLocalFiles, expectedSessionId: sessionId,
              });
            }
            if (folderJobIds.length > 0 && folderJobsPort) {
              await folderJobsPort.controlUploadFolders({
                expectedSessionId: sessionId, jobIds: folderJobIds, action: "cancel",
              });
            }
            break;
          }
          case "upload": {
            const pendingIds = [...new Set(rows.map((row) => row.pendingRequestId).filter((id): id is string => Boolean(id)))];
            if (pendingIds.length) onDeletePending?.(pendingIds);
            const ids = rows.filter((row) => !row.pendingRequestId && !row.isFolder).map((row) => row.taskId);
            const folderJobIds = rows.filter((row) => row.isFolder)
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            if (ids.length > 0 && transferPort) {
              await transferPort.removeRecords({
                transferIds: ids, deleteLocalFiles: false, expectedSessionId: sessionId,
              });
            }
            if ((uploadHiddenFolders > 0 || folderJobIds.length > 0) && folderJobsPort) {
              await folderJobsPort.controlUploadFolders({
                expectedSessionId: sessionId,
                jobIds: uploadHiddenFolders > 0 ? [] : folderJobIds,
                action: "cancel",
              });
            }
            break;
          }
          case "scrape":
            return;
          default: {
            const exhaustive: never = mutationTab;
            return exhaustive;
          }
        }
      } else {
        const cloudIds = rows.filter((row) => row.source === "cloud").map((row) => row.taskId);
        const pendingIds = [...new Set(rows.map((row) => row.pendingRequestId).filter((id): id is string => Boolean(id)))];
        if (pendingIds.length) onDeletePending?.(pendingIds);
        const downloadIds = rows.filter((row) => row.source === "download" && !row.pendingRequestId).map((row) => row.taskId);
        const uploadIds = rows.filter((row) => row.source === "upload" && !row.isFolder).map((row) => row.taskId);
        const folderRows = rows.filter((row) => row.source === "upload" && row.isFolder);
        let doneFolderIds: string[] = [];
        let cancelFolderIds: string[] = [];
        switch (mutationTab) {
          case "completed":
            doneFolderIds = folderRows
              .filter((row) => row.folderDone !== false)
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            cancelFolderIds = folderRows
              .filter((row) => row.folderDone === false)
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            break;
          case "cloud":
          case "download":
          case "upload":
            cancelFolderIds = folderRows
              .map((row) => row.taskId.startsWith("folder:") ? row.taskId.slice("folder:".length) : row.taskId);
            break;
          case "scrape":
            return;
          default: {
            const exhaustive: never = mutationTab;
            return exhaustive;
          }
        }
        if (cloudPort && canRemoveCloud) {
          for (const taskId of cloudIds) {
            await cloudPort.removeTask({
              expectedSessionId: sessionId, taskId, deleteFiles: deleteCloudFiles,
            });
          }
        }
        if (transferPort) {
          if (downloadIds.length > 0) {
            await transferPort.removeRecords({
              transferIds: downloadIds, deleteLocalFiles, expectedSessionId: sessionId,
            });
          }
          if (uploadIds.length > 0) {
            await transferPort.removeRecords({
              transferIds: uploadIds, deleteLocalFiles: false, expectedSessionId: sessionId,
            });
          }
        }
        if (folderJobsPort) {
          if (doneFolderIds.length > 0) {
            await folderJobsPort.controlUploadFolders({
              expectedSessionId: sessionId,
              jobIds: doneFolderIds,
              action: "remove",
            });
          }
          if (cancelFolderIds.length > 0) {
            await folderJobsPort.controlUploadFolders({
              expectedSessionId: sessionId,
              jobIds: cancelFolderIds,
              action: "cancel",
            });
          }
        }
      }
    } catch (raw) {
      inFlightKeysRef.current.delete(batchId);
      if (keys.length > 0) {
        const stillInFlight = new Set<string>();
        for (const otherKeys of inFlightKeysRef.current.values()) {
          for (const key of otherKeys) stillInFlight.add(key);
        }
        setHiddenKeys((previous) => {
          const next = new Set(previous);
          for (const key of keys) {
            if (!stillInFlight.has(key)) next.delete(key);
          }
          return next;
        });
      }
      const messageKey = raw && typeof raw === "object" && "messageKey" in raw
        ? (raw as { messageKey?: unknown }).messageKey
        : null;
      onError?.(resolveMessage(
        typeof messageKey === "string" ? messageKey : "",
        mode === "clear" ? labels.clearFailed : labels.removeFailed,
      ));
    } finally {
      inFlightKeysRef.current.delete(batchId);
      onChanged?.();
    }
  }, [activeTab, cloudPort, canRemoveCloud, transferPort, folderJobsPort, sessionId, onChanged, onError, onDeletePending, completedHiddenFolders, uploadHiddenFolders]);

  const handlePointerDown = (event: ReactPointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return;
    drag.current = {
      startX: event.clientX,
      startY: event.clientY,
      startRight: insets.right,
      startBottom: effectiveBottom,
      active: false,
      pointerId: event.pointerId,
    };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };

  const handlePointerMove = (event: ReactPointerEvent<HTMLButtonElement>) => {
    const state = drag.current;
    if (!state || state.pointerId !== event.pointerId) return;
    const dx = event.clientX - state.startX;
    const dy = event.clientY - state.startY;
    if (!state.active) {
      if (Math.hypot(dx, dy) <= DRAG_THRESHOLD) return;
      state.active = true;
      setDragging(true);
      setConfirm(null);
      setOpen(false);
      setDismissed(true);
    }
    event.preventDefault();
    setInsets(clampInsets({
      right: state.startRight - dx,
      bottom: state.startBottom - dy,
    }, viewport.width, viewport.height, box));
  };

  const endPointer = (event: ReactPointerEvent<HTMLButtonElement>, cancelled: boolean) => {
    const state = drag.current;
    if (!state || state.pointerId !== event.pointerId) return;
    drag.current = null;
    event.currentTarget.releasePointerCapture?.(event.pointerId);
    if (cancelled) {
      setInsets({ right: state.startRight, bottom: state.startBottom });
      setDragging(false);
      return;
    }
    if (state.active) {
      setDragging(false);
    } else {
      setDismissed(false);
      onOpenCreate(ballRef.current);
    }
  };

  const moveByKeyboard = (dx: number, dy: number) => {
    setInsets((prev) => clampInsets({
      right: prev.right - dx,
      bottom: prev.bottom - dy,
    }, viewport.width, viewport.height, box));
  };

  const handleBallKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onOpenCreate(ballRef.current);
      return;
    }
    if (event.key === "Escape" && open) {
      event.preventDefault();
      closePanel(true);
      return;
    }
    const step = event.shiftKey ? 48 : 16;
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      moveByKeyboard(-step, 0);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      moveByKeyboard(step, 0);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveByKeyboard(0, -step);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      moveByKeyboard(0, step);
    }
  };

  const handleTabKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = availableTabs.indexOf(activeTab);
    let next: Tab | null = null;
    if (event.key === "ArrowRight") next = availableTabs[(index + 1) % availableTabs.length] ?? null;
    else if (event.key === "ArrowLeft") next = availableTabs[(index - 1 + availableTabs.length) % availableTabs.length] ?? null;
    else if (event.key === "Home") next = availableTabs[0] ?? null;
    else if (event.key === "End") next = availableTabs[availableTabs.length - 1] ?? null;
    if (next === null) return;
    event.preventDefault();
    changeTab(next);
    tabRefs.current[availableTabs.indexOf(next)]?.focus();
  };

  const panelBottom = Math.min(
    effectiveBottom + BALL + 24.3,
    Math.max(MARGIN, viewport.height - PANEL_HEIGHT - MARGIN),
  );
  const panelRight = Math.min(insets.right, Math.max(MARGIN, viewport.width - PANEL_WIDTH - MARGIN));
  const bridgeHeight = Math.max(0, panelBottom - (effectiveBottom + BALL));
  const ballX = viewport.width - insets.right - BALL;

  return createPortal((
    <div className="mp-bubble-layer" data-dragging={dragging ? "true" : "false"}>
      <div
        className="mp-bubble-anchor"
        data-dragged={dragged ? "true" : "false"}
        style={{
          right: insets.right - MARGIN,
          bottom: effectiveBottom - MARGIN,
        }}
        onPointerEnter={(event) => {
          cancelHoverTimer();
          if (!dragging && !dismissed && event.pointerType !== "touch") openPanel();
        }}
        onPointerLeave={scheduleClose}
        onFocus={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
            cancelHoverTimer();
            if (!dragging && !dismissed) openPanel();
          }
        }}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) scheduleClose();
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape" && open) {
            // BUB-3: Escape steps back out of the confirmation before it
            // drops the whole panel, so a mis-click is recoverable.
            event.preventDefault();
            if (confirm) { setConfirm(null); return; }
            closePanel(true);
          }
        }}
      >
        {open ? (
          <>
            <div className="mp-bubble-bridge" style={{ right: MARGIN, height: bridgeHeight }}
              aria-hidden="true" />
            <BubblePanel
              tab={activeTab}
              cloud={cloud}
              upload={upload}
              download={download}
              scrape={scrape}
              completedRows={completedRows}
              completedHiddenFolderCount={completedHiddenFolders}
              canMutate={Boolean(cloudPort || transferPort || folderJobsPort) && !confirm}
              style={{ right: panelRight - (insets.right - MARGIN), bottom: panelBottom - (effectiveBottom - MARGIN), ...(reducedMotion ? { animation: "none" } : {}) }}
              onTabKeyDown={handleTabKeyDown}
              onTabChange={changeTab}
              tabRefs={tabRefs}
              // UI-65: the page opens under the panel, so the panel makes way. The next hover shows it again.
              onOpenFull={(next) => { setOpen(false); onOpenFull(next); }}
              onOpenCreate={onOpenCreate}
              onClose={() => closePanel(true)}
              onOpenFailed={(kind) => { setOpen(false); onOpenFailed(kind); }}
              onRequestRemove={(row) => {
                switch (activeTab) {
                  case "download":
                  case "upload":
                  case "cloud":
                  case "completed":
                    setConfirm({ mode: "delete", rows: [row] });
                    return;
                  case "scrape":
                    return;
                  default: {
                    const exhaustive: never = activeTab;
                    return exhaustive;
                  }
                }
              }}
              onRequestClear={() => {
                switch (activeTab) {
                  case "download":
                  case "upload":
                  case "cloud":
                  case "completed":
                    setConfirm({ mode: "clear", rows: tabRows });
                    return;
                  case "scrape":
                    return;
                  default: {
                    const exhaustive: never = activeTab;
                    return exhaustive;
                  }
                }
              }}
              onScrapeAction={(action) => {
                flushSync(() => setOpen(false));
                onScrapeAction?.(action);
              }}
              confirmOverlay={confirm ? (
                <BubbleConfirm
                  mode={confirm.mode}
                  tab={activeTab}
                  rows={confirm.rows}
                  hiddenFolders={confirm.mode === "clear" ? hiddenFoldersForTab(activeTab) : 0}
                  onCancel={() => setConfirm(null)}
                  onConfirm={(values) => { void runMutation(confirm, values); }}
                />
              ) : null}
            />
          </>
        ) : null}
        <ActionButton intent="row"
          ref={ballRef}
          className="mp-bubble-ball mp-press"
          style={{ left: MARGIN, bottom: MARGIN, ...(reducedMotion ? { transform: "none" } : {}) }}
          aria-label={labels.ariaLabel(activeTotal)}
          title={labels.ariaLabel(activeTotal)}
          aria-expanded={open}
          aria-controls={open ? `mp-bubble-panel-${activeTab}` : undefined}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={(event) => endPointer(event, false)}
          onPointerCancel={(event) => endPointer(event, true)}
          onKeyDown={handleBallKeyDown}
          onDragStart={(event) => event.preventDefault()}
          data-badge={activeTotal > 0 ? "true" : "false"}
          data-ball-x={Math.round(ballX)}
        >
          {/* Prototype .ball .ring: real cloud progress; track only when nothing is measurable */}
          <svg className="mp-bubble-ring" viewBox="0 0 50 50" aria-hidden="true">
            <circle className="mp-bubble-ring-track" cx="25" cy="25" r="22" />
            {cloud && (cloud.totalBytes ?? 0) > 0 ? (
              <circle className="mp-bubble-ring-fill" cx="25" cy="25" r="22" pathLength={100}
                strokeDasharray="100" transform="rotate(-90 25 25)"
                strokeDashoffset={100 - Math.round(100 * Math.min(1, (cloud.transferredBytes ?? 0) / (cloud.totalBytes ?? 1)))} />
            ) : null}
          </svg>
          <Icon name="download" size={22} />
          {activeTotal > 0 ? (
            <span className="mp-bubble-badge" aria-hidden="true">{activeTotal > 99 ? "99+" : activeTotal}</span>
          ) : null}
        </ActionButton>
      </div>
    </div>
  ), document.body);
}
