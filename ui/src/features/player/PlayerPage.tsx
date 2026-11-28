import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../../components";
import "../../components/styles/features/player.css";
import { zhCN } from "../../locales/zh-CN";
import {
  Filmstrip,
  ViewerClosedCard,
  ViewerMoreMenu,
  ViewerWindowTopBar,
  type OpenedPlayback,
  type PlaybackPort,
  type ViewerHostAction,
} from "../viewer";
import { PlayerBottomBar } from "./components/PlayerBottomBar";
import { PlayerLoadingCover } from "./components/PlayerLoadingCover";
import { PlayerOverlays } from "./components/PlayerOverlays";
import { PlayerPopovers } from "./components/PlayerPopovers";
import { useControlsAutoHide } from "./hooks/useControlsAutoHide";
import { usePlayerKeyboard } from "./hooks/usePlayerKeyboard";
import { usePlayerSession } from "./hooks/usePlayerSession";
import type { PlayerMenuKind, PlayerPort, PlayerSettingsTab, PlayerState } from "./state/types";

const NOOP = () => undefined;

export interface PlayerPageProps {
  port: PlaybackPort;
  playerPort?: PlayerPort;
  entryId: string;
  sessionId: string;
  initialOpened?: OpenedPlayback;
  initialPlayerState?: PlayerState;
  portrait?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
  onClose?: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
  onLoadingCoverReady?: () => void;
}

export function PlayerPage({
  port,
  playerPort,
  entryId,
  sessionId,
  initialOpened,
  initialPlayerState,
  portrait = false,
  capabilities,
  onClose,
  onSessionChanged,
  onLoadingCoverReady = NOOP,
}: PlayerPageProps) {
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);
  const [activeMenu, setActiveMenu] = useState<PlayerMenuKind>(null);
  const [settingsTab, setSettingsTab] = useState<PlayerSettingsTab>("subtitle");
  const [externalDialogOpen, setExternalDialogOpen] = useState(false);
  const [filmstripCollapsed, setFilmstripCollapsed] = useState(false);
  const [isSeeking, setIsSeeking] = useState(false);
  const [thumbnailsDeferred, setThumbnailsDeferred] = useState(true);

  useEffect(() => {
    setThumbnailsDeferred(true);
    const timer = window.setTimeout(() => setThumbnailsDeferred(false), 300);
    return () => window.clearTimeout(timer);
  }, [entryId, initialOpened?.generation]);

  const releaseFilmstripThumbnails = useCallback(() => setThumbnailsDeferred(false), []);
  const handleLoadingCoverReady = useCallback(() => {
    releaseFilmstripThumbnails();
    onLoadingCoverReady();
  }, [onLoadingCoverReady, releaseFilmstripThumbnails]);

  const closeActiveMenu = useCallback(() => {
    setActiveMenu(null);
    setMoreMenuOpen(false);
  }, []);

  const {
    opened,
    currentKey,
    playerState,
    boundary,
    setBoundary,
    keepLongEdge,
    actionNotice,
    setActionNotice,
    recoveredNotice,
    qualityFallbackOpen,
    setQualityFallbackOpen,
    subtitleFailedOpen,
    setSubtitleFailedOpen,
    externalPlayers,
    sessionClosedCode,
    subtitleStyle,
    updateSubtitleStyle,
    isDraggingRef,
    togglePlayPause,
    seekTo,
    seekBy,
    setRate,
    setVolume,
    switchVariant,
    selectTrack,
    pickSubtitle,
    refreshStream,
    launchExternal,
    setFullscreen,
    stepPrev,
    stepNext,
    selectEntry,
    closeViewer,
    triggerHostAction,
    dismissResumeNotice,
    serverSubtitles,
  } = usePlayerSession({
    port,
    playerPort,
    entryId,
    sessionId,
    initialOpened,
    initialPlayerState,
    onClose,
    onSessionChanged,
    onCloseActiveMenu: closeActiveMenu,
    subtitleTabVisible: activeMenu === "settings" && settingsTab === "subtitle",
  });

  const rootRef = useRef<HTMLElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const qualityBtnRef = useRef<HTMLButtonElement>(null);
  const rateBtnRef = useRef<HTMLButtonElement>(null);
  const subtitleBtnRef = useRef<HTMLButtonElement>(null);
  const settingsBtnRef = useRef<HTMLButtonElement>(null);
  const externalBtnRef = useRef<HTMLButtonElement>(null);
  const fullscreenBtnRef = useRef<HTMLButtonElement>(null);

  const anyMenuOpen =
    moreMenuOpen ||
    activeMenu !== null ||
    externalDialogOpen ||
    qualityFallbackOpen ||
    subtitleFailedOpen ||
    boundary !== null;

  const {
    controlsHidden,
    revealControls,
    handleControlsPointerEnter,
    handleControlsPointerLeave,
    handleControlsFocusCapture,
    handleControlsBlurCapture,
  } = useControlsAutoHide({
    phase: playerState.phase,
    menuOpen: anyMenuOpen,
    isDragging: isSeeking,
  });

  const items = opened?.film.items ?? [];
  const currentIndex = opened?.film.currentIndex ?? 0;
  const currentItem = items[currentIndex];
  const isAudio = currentItem?.category === "audio";
  const regionLabel = isAudio ? zhCN.player.audioRegionLabel : zhCN.player.regionLabel;
  const displayName = opened?.name ?? currentItem?.name ?? regionLabel;
  const mergedCapabilities = capabilities ?? opened?.capabilities;
  const hasFullscreen = Boolean(playerPort?.setFullscreen);

  const handleToggleCollapse = useCallback(() => {
    setFilmstripCollapsed((prev) => !prev);
  }, []);

  const handleToggleMenu = useCallback((menu: PlayerMenuKind, tab?: PlayerSettingsTab) => {
    setMoreMenuOpen(false);
    setActiveMenu(menu);
    if (tab) setSettingsTab(tab);
  }, []);

  const handleDragChange = useCallback(
    (dragging: boolean) => {
      isDraggingRef.current = dragging;
      setIsSeeking(dragging);
    },
    [isDraggingRef],
  );

  const handleMoreSelect = useCallback(
    async (action: ViewerHostAction) => {
      const res = await triggerHostAction(action);
      if (res.accepted && res.route === "workspace") {
        setActionNotice(zhCN.viewer.hostActionAccepted);
      } else if (!res.accepted) {
        setActionNotice(zhCN.viewer.hostActionFailed);
      }
    },
    [triggerHostAction, setActionNotice],
  );

  usePlayerKeyboard({
    playerState,
    moreMenuOpen,
    activeMenu,
    externalDialogOpen,
    hasFullscreen,
    moreBtnRef,
    fullscreenBtnRef,
    revealControls,
    setMoreMenuOpen,
    togglePlayPause: () => void togglePlayPause(),
    seekTo: (ms) => void seekTo(ms),
    seekBy: (delta) => void seekBy(delta),
    setVolume: (vol, muted) => void setVolume(vol, muted),
    setFullscreen: (fs) => void setFullscreen(fs),
    closeViewer: () => void closeViewer(),
  });

  if (sessionClosedCode) {
    return <ViewerClosedCard onClose={() => void closeViewer()} />;
  }

  const hiddenTabIndex = controlsHidden ? -1 : undefined;

  return (
    <main
      ref={rootRef}
      className={`mp-viewer-root mp-player-root${controlsHidden ? " mp-player-root--controls-hidden" : ""}`}
      aria-label={regionLabel}
      onPointerMove={revealControls}
      onFocusCapture={handleControlsFocusCapture}
      onBlurCapture={(e) => handleControlsBlurCapture(e.relatedTarget, rootRef.current)}
    >
      <div className="mp-viewer-stage mp-player-stage">
        <div className="mp-player-surface" data-testid="player-native-surface" />
        <PlayerLoadingCover
          port={port}
          sessionId={sessionId}
          sessionKey={currentKey}
          item={currentItem}
          phase={playerState.phase}
          onReady={handleLoadingCoverReady}
        />

        <button
          type="button"
          className={`mp-viewer-side-nav mp-viewer-side-nav--prev mp-player-chrome${controlsHidden ? " mp-player-chrome--hidden" : ""}`}
          aria-label={zhCN.player.prevItem}
          tabIndex={hiddenTabIndex}
          inert={controlsHidden || undefined}
          aria-hidden={controlsHidden || undefined}
          onPointerEnter={handleControlsPointerEnter}
          onPointerLeave={handleControlsPointerLeave}
          onClick={stepPrev}
        >
          <Icon name="chevron-left" size={20} />
        </button>

        <button
          type="button"
          className={`mp-viewer-side-nav mp-viewer-side-nav--next mp-player-chrome${controlsHidden ? " mp-player-chrome--hidden" : ""}`}
          aria-label={zhCN.player.nextItem}
          tabIndex={hiddenTabIndex}
          inert={controlsHidden || undefined}
          aria-hidden={controlsHidden || undefined}
          onPointerEnter={handleControlsPointerEnter}
          onPointerLeave={handleControlsPointerLeave}
          onClick={stepNext}
        >
          <Icon name="chevron-right" size={20} />
        </button>

        <PlayerOverlays
          playerState={playerState}
          recoveredNotice={recoveredNotice}
          actionNotice={actionNotice}
          boundary={boundary}
          qualityFallbackOpen={qualityFallbackOpen}
          subtitleFailedOpen={subtitleFailedOpen}
          externalDialogOpen={externalDialogOpen}
          externalPlayers={externalPlayers}
          externalBtnRef={externalBtnRef}
          onRestartFromBeginning={() => {
            dismissResumeNotice();
            void seekTo(0);
          }}
          onDismissResumeNotice={dismissResumeNotice}
          onRefreshStream={() => void refreshStream()}
          onDismissQualityFallback={() => setQualityFallbackOpen(false)}
          onDismissSubtitleFailed={() => setSubtitleFailedOpen(false)}
          onDismissBoundary={() => setBoundary(null)}
          onStepPrev={stepPrev}
          onStepNext={stepNext}
          onCloseExternalDialog={() => setExternalDialogOpen(false)}
          onConfirmExternalPlayer={(id) => void launchExternal(id)}
        />

        <PlayerPopovers
          activeMenu={activeMenu}
          settingsTab={settingsTab}
          playerState={playerState}
          subtitleStyleSupported={Boolean(playerPort?.setSubtitleStyle)}
          subtitleStyle={subtitleStyle}
          qualityBtnRef={qualityBtnRef}
          rateBtnRef={rateBtnRef}
          subtitleBtnRef={subtitleBtnRef}
          settingsBtnRef={settingsBtnRef}
          onCloseMenu={() => setActiveMenu(null)}
          onChangeTab={setSettingsTab}
          onSwitchVariant={(id) => void switchVariant(id)}
          onSetRate={(rate) => void setRate(rate)}
          onSelectTrack={(kind, id) => void selectTrack(kind, id)}
          onPickSubtitle={() => void pickSubtitle()}
          serverSubtitles={serverSubtitles.view}
          onSelectServerSubtitle={(matchId) => void serverSubtitles.load(matchId)}
          onRetryServerSubtitles={() => void serverSubtitles.retry()}
          onSetVolume={(vol, muted) => void setVolume(vol, muted)}
          onUpdateSubtitleStyle={(style) => void updateSubtitleStyle(style)}
        />
      </div>

      <div className="mp-viewer-top-reveal" onPointerEnter={revealControls} aria-hidden="true" />
      <ViewerWindowTopBar
        title={displayName}
        className="mp-player-topbar mp-player-chrome"
        hidden={controlsHidden}
        onClose={() => void closeViewer()}
        onMinimize={() => void port.minimizeWindow?.().catch(() => undefined)}
        onToggleMaximize={() => void port.toggleMaximizeWindow?.().catch(() => undefined)}
        onPointerEnter={handleControlsPointerEnter}
        onPointerLeave={handleControlsPointerLeave}
        extraActions={
          <button
            ref={moreBtnRef}
            type="button"
            className="mp-viewer-icon-btn"
            aria-label={zhCN.viewer.moreActions}
            aria-haspopup="menu"
            aria-expanded={moreMenuOpen}
            tabIndex={hiddenTabIndex}
            onClick={() => {
              setActiveMenu(null);
              setMoreMenuOpen((prev) => !prev);
            }}
          >
            <Icon name="ellipsis" size={20} />
          </button>
        }
      />

      <ViewerMoreMenu
        open={moreMenuOpen}
        starred={opened?.starred}
        keepLongEdge={keepLongEdge}
        capabilities={mergedCapabilities}
        triggerRef={moreBtnRef}
        onClose={() => setMoreMenuOpen(false)}
        onSelect={(action) => void handleMoreSelect(action)}
      />

      <div className="mp-player-bottom-dock">
        <PlayerBottomBar
          playerState={playerState}
          controlsHidden={controlsHidden}
          activeMenu={activeMenu}
          settingsTab={settingsTab}
          externalPlayers={externalPlayers}
          hasFullscreen={hasFullscreen}
          qualityBtnRef={qualityBtnRef}
          rateBtnRef={rateBtnRef}
          subtitleBtnRef={subtitleBtnRef}
          settingsBtnRef={settingsBtnRef}
          externalBtnRef={externalBtnRef}
          fullscreenBtnRef={fullscreenBtnRef}
          onTogglePlayPause={() => void togglePlayPause()}
          onPrev={stepPrev}
          onNext={stepNext}
          onSeek={(ms) => void seekTo(ms)}
          onDragChange={handleDragChange}
          onToggleMenu={handleToggleMenu}
          onOpenExternalDialog={() => {
            setActiveMenu(null);
            setMoreMenuOpen(false);
            setExternalDialogOpen(true);
          }}
          onToggleFullscreen={() => void setFullscreen(!playerState.fullscreen)}
          onPointerEnter={handleControlsPointerEnter}
          onPointerLeave={handleControlsPointerLeave}
        />

        <div
          className={`mp-player-chrome mp-player-filmstrip-wrap${controlsHidden ? " mp-player-chrome--hidden" : ""}`}
          inert={controlsHidden || undefined}
          aria-hidden={controlsHidden || undefined}
          onPointerEnter={handleControlsPointerEnter}
          onPointerLeave={handleControlsPointerLeave}
        >
          <Filmstrip
            items={items}
            currentIndex={currentIndex}
            sessionId={sessionId}
            sessionKey={currentKey}
            port={port}
            portrait={portrait}
            collapsed={filmstripCollapsed}
            thumbnailsDeferred={thumbnailsDeferred}
            onToggleCollapse={handleToggleCollapse}
            onSelectEntry={selectEntry}
          />
        </div>
      </div>
    </main>
  );
}
