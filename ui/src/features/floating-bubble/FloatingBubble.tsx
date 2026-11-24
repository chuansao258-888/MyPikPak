import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { Button, Icon, ProgressBar } from "../../components";
import { formatByteSize } from "../../domain/format";
import type { QueueSectionSummary, QueueSummary } from "../../domain/queues";
import { zhCN } from "../../locales/zh-CN";

const labels = zhCN.bubble;

type Tab = "cloud" | "upload" | "completed";
type FailedKind = "cloud" | "upload" | "download";

const TAB_ORDER: readonly Tab[] = ["cloud", "upload", "completed"];
const PANEL_WIDTH = 340;
const PANEL_HEIGHT = 266.4;
const BALL = 56;
const MARGIN = 8;
const DRAG_THRESHOLD = 5;
const LEAVE_DELAY = 120;

interface Insets {
  right: number;
  bottom: number;
}

export interface FloatingBubbleProps {
  sessionId: string;
  summary: QueueSummary | null;
  onOpenCreate: (origin: HTMLElement | null) => void;
  onOpenFull: (tab: Tab) => void;
  onOpenFailed: (kind: FailedKind) => void;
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

export function FloatingBubble({ sessionId, summary, onOpenCreate, onOpenFull, onOpenFailed }: FloatingBubbleProps) {
  const current = summary && summary.sessionId === sessionId ? summary : null;
  const cloud = current?.cloud;
  const upload = current?.upload;
  const download = current?.download;
  const activeTotal = (cloud?.activeCount ?? 0) + (upload?.activeCount ?? 0) + (download?.activeCount ?? 0);
  const box = activeTotal > 0 ? 64 : BALL;

  const [viewport, setViewport] = useState(() => ({
    width: typeof window === "undefined" ? 1440 : window.innerWidth,
    height: typeof window === "undefined" ? 900 : window.innerHeight,
  }));
  const [insets, setInsets] = useState<Insets>({ right: 36, bottom: 20 });
  const [barTop, setBarTop] = useState<number | null>(null);
  const [open, setOpen] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [tab, setTab] = useState<Tab>("cloud");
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

  const effectiveBottom = barTop === null
    ? insets.bottom
    : Math.min(
        Math.max(insets.bottom, viewport.height - barTop + MARGIN),
        Math.max(MARGIN, viewport.height - box - MARGIN),
      );

  useEffect(() => {
    const updateViewport = () => {
      const width = window.innerWidth;
      const height = window.innerHeight;
      setViewport({ width, height });
      setInsets((prev) => clampInsets(prev, width, height, box));
      setBarTop(selectionBarTop());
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
    const update = () => setBarTop(selectionBarTop());
    update();
    const observer = typeof MutationObserver === "undefined" ? null : new MutationObserver(update);
    observer?.observe(document.body, {
      attributes: true,
      subtree: true,
      attributeFilter: ["data-open", "class", "style"],
    });
    return () => observer?.disconnect();
  }, []);

  useEffect(() => {
    setInsets((prev) => clampInsets(prev, viewport.width, viewport.height, box));
  }, [box, viewport.width, viewport.height]);

  useEffect(() => () => {
    if (hoverTimer.current !== null) window.clearTimeout(hoverTimer.current);
  }, []);

  const cancelHoverTimer = () => {
    if (hoverTimer.current !== null) {
      window.clearTimeout(hoverTimer.current);
      hoverTimer.current = null;
    }
  };

  const scheduleClose = () => {
    cancelHoverTimer();
    hoverTimer.current = window.setTimeout(() => {
      setOpen(false);
      setDismissed(false);
    }, LEAVE_DELAY);
  };

  const closePanel = (refocus: boolean) => {
    setOpen(false);
    setDismissed(true);
    if (refocus) ballRef.current?.focus({ preventScroll: true });
  };

  const handlePointerDown = (event: ReactPointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return;
    drag.current = {
      startX: event.clientX,
      startY: event.clientY,
      startRight: insets.right,
      startBottom: insets.bottom,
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
    const index = TAB_ORDER.indexOf(tab);
    let next: Tab | null = null;
    if (event.key === "ArrowRight") next = TAB_ORDER[(index + 1) % TAB_ORDER.length] ?? null;
    else if (event.key === "ArrowLeft") next = TAB_ORDER[(index - 1 + TAB_ORDER.length) % TAB_ORDER.length] ?? null;
    else if (event.key === "Home") next = TAB_ORDER[0] ?? null;
    else if (event.key === "End") next = TAB_ORDER[TAB_ORDER.length - 1] ?? null;
    if (next === null) return;
    event.preventDefault();
    setTab(next);
    tabRefs.current[TAB_ORDER.indexOf(next)]?.focus();
  };

  const panelBottom = Math.min(
    effectiveBottom + BALL + 24.3,
    Math.max(MARGIN, viewport.height - PANEL_HEIGHT - MARGIN),
  );
  const panelRight = Math.min(insets.right, Math.max(MARGIN, viewport.width - PANEL_WIDTH - MARGIN));
  const bridgeHeight = Math.max(0, panelBottom - (effectiveBottom + BALL));
  const ballX = viewport.width - insets.right - BALL;

  const renderRecent = (section: QueueSectionSummary | undefined, empty: string) => {
    if (!section || section.recent.length === 0) {
      return <p className="mp-bubble-empty">{empty}</p>;
    }
    return (
      <ul className="mp-bubble-recent">
        {section.recent.slice(0, 3).map((item) => (
          <li key={item.taskId} className="mp-bubble-recent-row">
            <span className="mp-bubble-dot" data-state={item.state} aria-hidden="true" />
            <span className="mp-bubble-recent-name" title={item.name}>{item.name}</span>
            <small>{(labels.state as Record<string, string>)[item.state] ?? item.state}</small>
          </li>
        ))}
      </ul>
    );
  };

  const completedRow = (kind: FailedKind, section: QueueSectionSummary | undefined, title: string) => {
    const failed = section?.failedCount ?? 0;
    return (
      <div className="mp-bubble-completed-row" key={kind}>
        <span className="mp-bubble-completed-title">{title}</span>
        <span>{labels.completedCount(section?.completedCount ?? 0)}</span>
        {failed > 0 ? (
          <button type="button" className="mp-bubble-failed mp-press"
            onClick={() => onOpenFailed(kind)}>{labels.failedCount(failed)}</button>
        ) : (
          <span className="mp-bubble-nofail">{labels.failedCount(0)}</span>
        )}
      </div>
    );
  };

  return (
    <div className="mp-bubble-layer" data-dragging={dragging ? "true" : "false"}>
      <div
        className="mp-bubble-anchor"
        style={{
          right: insets.right - MARGIN,
          bottom: effectiveBottom - MARGIN,
        }}
        onPointerEnter={(event) => {
          cancelHoverTimer();
          if (!dragging && !dismissed && event.pointerType !== "touch") setOpen(true);
        }}
        onPointerLeave={scheduleClose}
        onFocus={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
            cancelHoverTimer();
            if (!dragging && !dismissed) setOpen(true);
          }
        }}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) scheduleClose();
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape" && open) {
            event.preventDefault();
            closePanel(true);
          }
        }}
      >
        {open ? (
          <>
            <div className="mp-bubble-bridge" style={{ right: MARGIN, height: bridgeHeight }}
              aria-hidden="true" />
            <section
              className="mp-bubble-panel mp-glass"
              aria-label={labels.panelAria}
              style={{ right: panelRight - (insets.right - MARGIN), bottom: panelBottom - (effectiveBottom - MARGIN) }}
            >
              <header className="mp-bubble-titlebar">
                <strong>{labels.panelTitle}</strong>
                <div className="mp-bubble-title-actions">
                  <Button variant="ghost" size="sm" onClick={() => onOpenFull(tab)}>{labels.fullTransfers}</Button>
                  <Button variant="ghost" size="sm" onClick={() => closePanel(true)}>{labels.collapse}</Button>
                </div>
              </header>
              <div className="mp-bubble-tabs" role="tablist" aria-label={labels.tabsAria}
                onKeyDown={handleTabKeyDown}>
                {TAB_ORDER.map((item, index) => (
                  <button
                    key={item}
                    ref={(element) => { tabRefs.current[index] = element; }}
                    type="button"
                    role="tab"
                    id={`mp-bubble-tab-${item}`}
                    aria-selected={tab === item}
                    aria-controls={`mp-bubble-panel-${item}`}
                    tabIndex={tab === item ? 0 : -1}
                    className="mp-bubble-tab mp-press"
                    onClick={() => setTab(item)}>
                    {labels.tabs[item]}
                  </button>
                ))}
              </div>
              <div className="mp-bubble-body" role="tabpanel" id={`mp-bubble-panel-${tab}`}
                aria-labelledby={`mp-bubble-tab-${tab}`}>
                {tab === "cloud" ? (
                  <div className="mp-bubble-section">
                    <div className="mp-bubble-metrics">
                      <span>{labels.activeCount(cloud?.activeCount ?? 0)}</span>
                      {cloud && (cloud.totalBytes ?? 0) > 0 ? (
                        <small>{formatByteSize(cloud.transferredBytes ?? 0, "file", "—")} / {formatByteSize(cloud.totalBytes ?? null, "file", "—")}</small>
                      ) : null}
                    </div>
                    {cloud && (cloud.totalBytes ?? 0) > 0 ? (
                      <ProgressBar value={(cloud.transferredBytes ?? 0) / (cloud.totalBytes ?? 1)} label={labels.tabs.cloud} />
                    ) : null}
                    {(cloud?.unresolvedCount ?? 0) > 0 ? (
                      <p className="mp-bubble-unresolved">{labels.unresolvedCount(cloud?.unresolvedCount ?? 0)}</p>
                    ) : null}
                    {renderRecent(cloud, labels.emptyCloud)}
                  </div>
                ) : tab === "upload" ? (
                  <div className="mp-bubble-section">
                    <div className="mp-bubble-metrics">
                      <span>{labels.activeCount(upload?.activeCount ?? 0)}</span>
                    </div>
                    {renderRecent(upload, labels.emptyUpload)}
                  </div>
                ) : (
                  <div className="mp-bubble-section mp-bubble-completed">
                    {completedRow("cloud", cloud, labels.tabs.cloud)}
                    {completedRow("upload", upload, labels.tabs.upload)}
                    {completedRow("download", download, labels.downloadHistory)}
                    {(cloud?.failedCount ?? 0) + (upload?.failedCount ?? 0) + (download?.failedCount ?? 0) === 0 ? (
                      <p className="mp-bubble-empty">{labels.emptyCompleted}</p>
                    ) : null}
                  </div>
                )}
              </div>
            </section>
          </>
        ) : null}
        <button
          ref={ballRef}
          type="button"
          className="mp-bubble-ball mp-press"
          style={{ left: MARGIN, bottom: MARGIN }}
          aria-label={labels.ariaLabel(activeTotal)}
          aria-expanded={open}
          aria-controls={open ? `mp-bubble-panel-${tab}` : undefined}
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
        </button>
      </div>
    </div>
  );
}
