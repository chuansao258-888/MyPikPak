import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { Button, Icon, IconButton, MediaStepButton, NoticeCard } from "../../components";
import { Thumb } from "../../components/Thumb";
import { isReducedMotionActive } from "../../components/motion";
import { useShortcut } from "../../components/shortcuts";
import { isTarName } from "../../domain/cloud";
import { zhCN } from "../../locales/zh-CN";
import { Filmstrip } from "./components/Filmstrip";
import { ViewerClosedCard } from "./components/ViewerClosedCard";
import { ViewerMoreMenu } from "./components/ViewerMoreMenu";
import { ViewerUnsupportedCard } from "./components/ViewerUnsupportedCard";
import { ViewerWindowTopBar } from "./components/ViewerWindowTopBar";
import { useViewerSession } from "./hooks/useViewerSession";
import { hostActionNotice } from "./state/hostActionNotice";
import { resolveViewerControls } from "./state/shared";
import { fitPlaceholder, getEffectiveScale } from "./state/transform";
import type { OpenedPlayback, PlaybackPort, ViewerHostAction } from "./state/types";

export interface ViewerPageProps {
  port: PlaybackPort;
  entryId: string;
  sessionId: string;
  initialOpened?: OpenedPlayback;
  portrait?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
  shared?: boolean;
  onClose?: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
}

export function ViewerPage({
  port,
  entryId,
  sessionId,
  initialOpened,
  portrait = false,
  capabilities,
  shared,
  onClose,
  onSessionChanged,
}: ViewerPageProps) {
  const {
    opened,
    currentKey,
    loadStatus,
    loadErrorCode,
    image,
    thumbPreviewUrl,
    dropThumbPreview,
    boundary,
    recovered,
    keepLongEdge,
    actionNotice,
    setActionNotice,
    sessionClosedCode,
    transform,
    dispatchTransform,
    stepPrev,
    stepNext,
    selectEntry,
    retryLoad,
    dismissBoundary,
    closeViewer,
    triggerHostAction,
  } = useViewerSession({ port, entryId, sessionId, initialOpened, onClose, onSessionChanged });

  const [menuOpen, setMenuOpen] = useState(false);
  const [filmstripCollapsed, setFilmstripCollapsed] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [downloading, setDownloading] = useState(false);
  const [savingShared, setSavingShared] = useState(false);
  const [chromeHidden, setChromeHidden] = useState(false);
  /** VWR-B04b: the original that has loaded in the page and may cover the small picture. */
  const [loadedImageUrl, setLoadedImageUrl] = useState<string | null>(null);
  const [thumbnailSize, setThumbnailSize] = useState<{ url: string; width: number; height: number } | null>(null);
  const [stageSize, setStageSize] = useState({ width: 0, height: 0 });
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const dragOriginRef = useRef<{ x: number; y: number } | null>(null);
  const chromeTimerRef = useRef<number | null>(null);

  const reducedMotion = isReducedMotionActive();
  const items = opened?.film.items ?? [];
  const currentIndex = opened?.film.currentIndex ?? 0;
  const currentItem = items[currentIndex];
  const displayName = opened?.name ?? currentItem?.name ?? zhCN.viewer.regionLabel;
  const controlPolicy = resolveViewerControls(
    shared ?? opened?.shared ?? false,
    capabilities ?? opened?.capabilities,
  );
  const mergedCapabilities = controlPolicy.capabilities;

  const revealChrome = useCallback(() => {
    setChromeHidden(false);
    if (chromeTimerRef.current !== null) window.clearTimeout(chromeTimerRef.current);
    chromeTimerRef.current = window.setTimeout(() => setChromeHidden(true), 2_000);
  }, []);

  useEffect(() => {
    if (menuOpen) {
      if (chromeTimerRef.current !== null) window.clearTimeout(chromeTimerRef.current);
      setChromeHidden(false);
      return;
    }
    revealChrome();
    return () => {
      if (chromeTimerRef.current !== null) window.clearTimeout(chromeTimerRef.current);
    };
  }, [menuOpen, revealChrome]);

  const getDims = useCallback(() => {
    const rect = stageRef.current?.getBoundingClientRect();
    return {
      viewportWidth: stageSize.width || rect?.width || 1320,
      viewportHeight: stageSize.height || rect?.height || 640,
      imageWidth: image?.width ?? 0,
      imageHeight: image?.height ?? 0,
    };
  }, [stageSize.width, stageSize.height, image?.width, image?.height]);

  useLayoutEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const measure = () => {
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        setStageSize((prev) =>
          prev.width === rect.width && prev.height === rect.height
            ? prev
            : { width: rect.width, height: rect.height },
        );
        if (image?.width && image?.height) {
          dispatchTransform({
            type: "reclamp",
            viewportWidth: rect.width,
            viewportHeight: rect.height,
            imageWidth: image.width,
            imageHeight: image.height,
          });
        }
      }
    };
    measure();
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(measure);
      ro.observe(el);
      return () => ro.disconnect();
    }
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [image?.width, image?.height, dispatchTransform, filmstripCollapsed]);

  // MU-05: native non-passive wheel listener so preventDefault works and wheel zooms without Ctrl.
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const handleWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = el.getBoundingClientRect();
      dispatchTransform({
        type: "wheel_zoom",
        deltaY: event.deltaY,
        pointerX: event.clientX - rect.left,
        pointerY: event.clientY - rect.top,
        viewportWidth: rect.width || stageSize.width || 1320,
        viewportHeight: rect.height || stageSize.height || 640,
        imageWidth: image?.width ?? 0,
        imageHeight: image?.height ?? 0,
      });
    };
    el.addEventListener("wheel", handleWheel, { passive: false });
    return () => el.removeEventListener("wheel", handleWheel);
  }, [dispatchTransform, image?.width, image?.height, stageSize.width, stageSize.height]);

  const handleMoreSelect = useCallback(
    async (action: ViewerHostAction) => {
      if (action === "download") {
        if (downloading) return;
        setDownloading(true);
      }
      if (action === "saveShared") {
        if (savingShared) return;
        setSavingShared(true);
      }
      try {
        const res = await triggerHostAction(action);
        const notice = hostActionNotice(action, res);
        // The shown archive is about to be a folder. The files page tells the rest.
        if (res.accepted && action === "unpackTar") void closeViewer();
        else if (notice) setActionNotice(notice);
      } finally {
        if (action === "download") setDownloading(false);
        if (action === "saveShared") setSavingShared(false);
      }
    },
    [closeViewer, downloading, savingShared, triggerHostAction, setActionNotice],
  );

  useShortcut("viewer.prev", "ArrowLeft", (context) => {
    if (menuOpen) return;
    context.event.preventDefault();
    stepPrev();
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.next", "ArrowRight", (context) => {
    if (menuOpen) return;
    context.event.preventDefault();
    stepNext();
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.close", "Escape", (context) => {
    // LC-74: the card of an ended session has no menu to close first.
    if (menuOpen && !sessionClosedCode) {
      context.event.preventDefault();
      setMenuOpen(false);
      moreBtnRef.current?.focus();
      return;
    }
    context.event.preventDefault();
    void closeViewer();
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.zoom-in", ["=", "+"], (context) => {
    if (menuOpen || loadStatus !== "ready" || !image) return;
    context.event.preventDefault();
    dispatchTransform({ type: "zoom_in", ...getDims() });
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.zoom-out", ["-", "_"], (context) => {
    if (menuOpen || loadStatus !== "ready" || !image) return;
    context.event.preventDefault();
    dispatchTransform({ type: "zoom_out", ...getDims() });
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.fit", "0", (context) => {
    if (menuOpen || loadStatus !== "ready" || !image) return;
    context.event.preventDefault();
    dispatchTransform({ type: "set_fit" });
  }, { scope: "window", preventDefault: false });
  useShortcut("viewer.rotate", "r", (context) => {
    if (menuOpen || loadStatus !== "ready" || !image) return;
    context.event.preventDefault();
    dispatchTransform({ type: "rotate_cw", ...getDims() });
  }, { scope: "window", preventDefault: false });

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || loadStatus !== "ready") return;
    dragOriginRef.current = { x: event.clientX, y: event.clientY };
    setDragging(true);
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const origin = dragOriginRef.current;
    if (!origin) return;
    const dx = event.clientX - origin.x;
    const dy = event.clientY - origin.y;
    dragOriginRef.current = { x: event.clientX, y: event.clientY };
    dispatchTransform({ type: "pan_by", dx, dy, ...getDims() });
  };

  const handlePointerUp = () => {
    dragOriginRef.current = null;
    setDragging(false);
  };

  const dims = getDims();
  const hasReadyImage = loadStatus === "ready" && Boolean(image);
  const effectiveScale = getEffectiveScale(transform, dims);
  const zoomPercent = Math.round(effectiveScale * 100);
  const zoomText = hasReadyImage ? `${zoomPercent}%` : "—";
  const pageText = zhCN.viewer.pageLabel(items.length > 0 ? currentIndex + 1 : 0, items.length);
  if (sessionClosedCode) {
    return (
      <ViewerClosedCard
        windowTitle={displayName}
        onClose={() => void closeViewer()}
        port={port}
      />
    );
  }
  const placeholderSize = fitPlaceholder(
    stageSize.width, stageSize.height,
    currentItem?.width && currentItem?.height ? { width: currentItem.width, height: currentItem.height } : null,
    thumbnailSize?.url === thumbPreviewUrl ? thumbnailSize : null,
  );
  const imageStyle: CSSProperties | undefined = image
    ? {
        width: `${image.width}px`,
        height: `${image.height}px`,
        transform: `translate(calc(-50% + ${transform.panX}px), calc(-50% + ${transform.panY}px)) scale(${effectiveScale}) rotate(${transform.rotation}deg)`,
        ...(reducedMotion ? { animation: "none" } : {}),
      }
    : undefined;
  const previewStyle: CSSProperties | undefined = placeholderSize
    ? { width: placeholderSize.width, height: placeholderSize.height }
    : undefined;
  // VWR-B04b: the small picture stays opaque under the original, so the dark stage never shines through.
  const entranceClass = !thumbPreviewUrl ? "" : loadedImageUrl === image?.blobUrl ? " mp-viewer-image--entering" : " mp-viewer-image--waiting";

  return (
    <main className="mp-viewer-root mp-image-viewer-root" aria-label={zhCN.viewer.regionLabel} onPointerMove={revealChrome}>
      <div className="mp-viewer-top-reveal" onPointerEnter={revealChrome} aria-hidden="true" />
      <ViewerWindowTopBar
        title={displayName}
        hidden={chromeHidden}
        onClose={() => void closeViewer()}
        onMinimize={() => void port.minimizeWindow?.().catch(() => undefined)}
        onToggleMaximize={() => void port.toggleMaximizeWindow?.().catch(() => undefined)}
        onPointerEnter={() => {
          setChromeHidden(false);
          if (chromeTimerRef.current !== null) window.clearTimeout(chromeTimerRef.current);
        }}
        onPointerLeave={revealChrome}
        extraActions={
          <IconButton
            appearance="overlay"
            label={zhCN.viewer.moreActions}
            className="mp-viewer-icon-btn"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={(event) => { moreBtnRef.current = event.currentTarget; setMenuOpen((prev) => !prev); }}
          >
            <Icon name="ellipsis" size={20} />
          </IconButton>
        }
      />

      <ViewerMoreMenu
        open={menuOpen}
        starred={opened?.starred}
        keepLongEdge={keepLongEdge}
        capabilities={mergedCapabilities}
        triggerRef={moreBtnRef}
        onClose={() => setMenuOpen(false)}
        onSelect={(action) => void handleMoreSelect(action)}
      />

      <div ref={stageRef} className="mp-viewer-stage">
        <div
          className={`mp-viewer-canvas${dragging ? " mp-viewer-canvas--dragging" : ""}`}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
          onAnimationEnd={(event) => { if (event.animationName === "mp-viewer-image-fade-in") dropThumbPreview(); }}
        >
          {thumbPreviewUrl ? (
            <Thumb
              src={thumbPreviewUrl}
              alt={hasReadyImage ? "" : displayName}
              ariaHidden={hasReadyImage}
              imgClassName="mp-viewer-image mp-viewer-image--preview"
              draggable={false}
              fade={false}
              loading="eager"
              onLoad={(size) => setThumbnailSize({ url: thumbPreviewUrl, width: size.width, height: size.height })}
              style={{ ...previewStyle, opacity: undefined }}
            />
          ) : null}
          {hasReadyImage && image ? (
            <Thumb
              src={image.blobUrl}
              alt={displayName}
              imgClassName={`mp-viewer-image${entranceClass}`}
              style={{ ...imageStyle, opacity: undefined }}
              draggable={false}
              fade={false}
              loading="eager"
              decoding="sync"
              onLoad={() => {
                setLoadedImageUrl(image.blobUrl);
                if (reducedMotion) dropThumbPreview();
              }}
            />
          ) : null}
        </div>

        {/* UI-R65: edge previous/next share the player's stage-nav visuals and stay visible whenever
            they are available; hidden at the first/last item (the filmstrip keeps no group arrows). */}
        {currentIndex > 0 ? (
          <MediaStepButton direction="prev" aria-label={zhCN.viewer.prevImage} onClick={stepPrev} />
        ) : null}
        {currentIndex < items.length - 1 ? (
          <MediaStepButton direction="next" aria-label={zhCN.viewer.nextImage} onClick={stepNext} />
        ) : null}

        {recovered && loadStatus === "ready" ? (
          <div className="mp-viewer-recovered-pill" role="status">
            <Icon name="check" size={16} />
            <span>{zhCN.viewer.recoveredNotice}</span>
          </div>
        ) : null}

        {actionNotice ? (
          <div className="mp-viewer-recovered-pill" role="status">
            <span>{actionNotice}</span>
          </div>
        ) : null}

        {loadStatus === "failed" ? (
          <NoticeCard
            className="mp-viewer-overlay-card"
            tone="error"
            message={(
              <>
                <h2 className="mp-viewer-overlay-title">{zhCN.viewer.loadFailedTitle}</h2>
                <p className="mp-viewer-overlay-desc">{loadErrorCode === "rate_limited" ? zhCN.viewer.loadRateLimited : loadErrorCode === "network_failed" ? zhCN.viewer.loadNetworkFailed : loadErrorCode === "transfer_source_expired" ? zhCN.viewer.loadSourceExpired : zhCN.viewer.loadFailedDesc}</p>
              </>
            )}
            action={(
              <div className="mp-viewer-overlay-actions">
                <Button variant="primary" onClick={retryLoad}>
                  {zhCN.viewer.retryLoad}
                </Button>
              </div>
            )}
          />
        ) : null}

        {loadStatus === "unsupported" ? (
          <ViewerUnsupportedCard
            name={displayName}
            sizeBytes={currentItem?.sizeBytes ?? null}
            onDownload={() => void handleMoreSelect("download")}
            onUnpack={isTarName(displayName) && mergedCapabilities?.unpackTar !== false
              ? () => void handleMoreSelect("unpackTar")
              : undefined}
          />
        ) : null}

        {boundary ? (
          <div className="mp-viewer-overlay-card" role="status">
            <h2 className="mp-viewer-overlay-title">
              {boundary === "first" ? zhCN.viewer.boundaryFirstTitle : zhCN.viewer.boundaryLastTitle}
            </h2>
            <p className="mp-viewer-overlay-desc">{zhCN.viewer.boundaryDesc}</p>
            <div className="mp-viewer-overlay-actions">
              <Button variant="primary" onClick={dismissBoundary}>
                {zhCN.viewer.backToCurrent}
              </Button>
              {/* UI-69: with one single item there is nothing to go to in the other direction either. */}
              {items.length > 1 ? (
                <Button
                  variant="secondary"
                  appearance="overlay"
                  onClick={boundary === "first" ? stepNext : stepPrev}
                >
                  {boundary === "first" ? zhCN.viewer.nextItem : zhCN.viewer.prevItem}
                </Button>
              ) : null}
            </div>
          </div>
        ) : null}
      </div>

      <section
        aria-label={zhCN.viewer.filmstripLabel}
        className={`mp-viewer-bottom-band${filmstripCollapsed ? " mp-viewer-bottom-band--collapsed" : ""}`}
      >
        <div className="mp-viewer-bottom-band-row1">
          <div className="mp-viewer-floating-toolbar" role="toolbar" aria-label={zhCN.viewer.imageToolbarLabel}>
            <IconButton appearance="overlay" label={zhCN.viewer.zoomOut} className="mp-viewer-icon-btn"
              disabled={!hasReadyImage} onClick={() => dispatchTransform({ type: "zoom_out", ...dims })}>
              <span aria-hidden="true">−</span>
            </IconButton>
            <IconButton appearance="overlay" label={zhCN.viewer.zoomIn} className="mp-viewer-icon-btn"
              disabled={!hasReadyImage} onClick={() => dispatchTransform({ type: "zoom_in", ...dims })}>
              <span aria-hidden="true">+</span>
            </IconButton>
            <Button
              variant="ghost"
              appearance="overlay"
              className="mp-viewer-zoom-label"
              aria-label={zoomText}
              title={zhCN.viewer.actualSize}
              disabled={!hasReadyImage}
              onClick={() => dispatchTransform({ type: "set_actual_size" })}
            >
              {zoomText}
            </Button>
            <Button
              variant="secondary"
              appearance="overlay"
              disabled={!hasReadyImage}
              onClick={() => dispatchTransform({ type: "set_fit" })}
            >
              {zhCN.viewer.fitWindow}
            </Button>
            <IconButton appearance="overlay" label={zhCN.viewer.rotateRight}
              type="button"
              className="mp-viewer-rotate-btn"
              disabled={!hasReadyImage}
              onClick={() => dispatchTransform({ type: "rotate_cw", ...getDims() })}
            >
              <Icon name="rotate-cw" size={18} />
            </IconButton>
            {controlPolicy.showSaveShared ? (
              <Button
                variant="primary"
                size="sm"
                pending={savingShared}
                disabled={mergedCapabilities?.saveShared === false || savingShared}
                onClick={() => void handleMoreSelect("saveShared")}
              >
                {zhCN.viewer.saveShared}
              </Button>
            ) : (
              <IconButton appearance="overlay" label={zhCN.viewer.menuDownload} className="mp-viewer-icon-btn"
                pending={downloading}
                disabled={mergedCapabilities?.download === false || downloading}
                onClick={() => void handleMoreSelect("download")}>
                <Icon name="download" size={18} />
              </IconButton>
            )}
            <span className="mp-viewer-resolution">
              {hasReadyImage && image ? zhCN.viewer.resolution(image.width, image.height) : "—"}
            </span>
          </div>

          <div className="mp-viewer-bottom-counter">
            <span className="mp-viewer-filmstrip-page">{pageText}</span>
            <IconButton appearance="overlay" label={filmstripCollapsed ? zhCN.viewer.expandFilmstrip : zhCN.viewer.collapseFilmstrip}
              type="button"
              className="mp-viewer-filmstrip-toggle"
              aria-expanded={!filmstripCollapsed}
              onClick={() => setFilmstripCollapsed((c) => !c)}
            >
              <Icon name={filmstripCollapsed ? "chevron-up" : "chevron-down"} size={16} />
            </IconButton>
          </div>
        </div>

        <Filmstrip
          hideHeader
          items={items}
          currentIndex={currentIndex}
          sessionId={sessionId}
          sessionKey={currentKey}
          port={port}
          portrait={portrait}
          collapsed={filmstripCollapsed}
          onToggleCollapse={() => setFilmstripCollapsed((c) => !c)}
          onSelectEntry={selectEntry}
        />
      </section>
    </main>
  );
}
