import { useCallback, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { Icon, IconButton, MediaStepButton } from "../../components";
import "./player.css";
import { zhCN } from "../../locales/zh-CN";
import {
  Filmstrip,
  hostActionNotice,
  resolveViewerControls,
  ViewerClosedCard,
  openFailureText,
  ViewerMoreMenu,
  ViewerWindowTopBar,
  type ViewerFailureClass,
  type OpenedPlayback,
  type PlaybackPort,
  type ViewerHostAction,
} from "../viewer";
import { PlayerBottomBar } from "./components/PlayerBottomBar";
import { PlayerLoadingCover } from "./components/PlayerLoadingCover";
import { PlayerOverlays } from "./components/PlayerOverlays";
import { PlayerPopovers } from "./components/PlayerPopovers";
import { useControlsAutoHide } from "./hooks/useControlsAutoHide";
import { usePointerFocusReturn } from "./hooks/usePointerFocusReturn";
import { usePlayerKeyboard } from "./hooks/usePlayerKeyboard";
import { usePlayerSession } from "./hooks/usePlayerSession";
import { useSwitchPoster } from "./hooks/useSwitchPoster";
import { SubtitleAiDownloadDialog } from "./subtitleAi";
import type { PlayerMenuKind, PlayerPort, PlayerSettingsTab, PlayerState } from "./state/types";

export interface PlayerPageProps {
  port: PlaybackPort;
  playerPort?: PlayerPort;
  entryId: string;
  sessionId: string;
  initialOpened?: OpenedPlayback;
  initialPlayerState?: PlayerState;
  /** VWR-B17a-3: the early poster handle's URL, shown until the first frame. */
  initialPosterUrl?: string | null;
  portrait?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
  shared?: boolean;
  onClose?: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
  /** LC-74: picks the text of the code that ended the session. */
  classifyFailure?: (code: string) => ViewerFailureClass;
}

export function PlayerPage({
  port,
  playerPort,
  entryId,
  sessionId,
  initialOpened,
  initialPlayerState,
  initialPosterUrl = null,
  portrait = false,
  capabilities,
  shared,
  onClose,
  onSessionChanged,
  classifyFailure,
}: PlayerPageProps) {
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);
  const [activeMenu, setActiveMenu] = useState<PlayerMenuKind>(null);
  const [settingsTab, setSettingsTab] = useState<PlayerSettingsTab>("subtitle");
  const [externalDialogOpen, setExternalDialogOpen] = useState(false);
  const [filmstripCollapsed, setFilmstripCollapsed] = useState(false);
  const [isSeeking, setIsSeeking] = useState(false);
  const closeActiveMenu = useCallback(() => {
    setActiveMenu(null);
    setMoreMenuOpen(false);
  }, []);

  const {
    opened,
    currentKey,
    playerState,
    pendingNav,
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
    reconnectStream,
    launchExternal,
    setFullscreen,
    stepPrev,
    stepNext,
    selectEntry,
    closeViewer,
    triggerHostAction,
    dismissResumeNotice,
    serverSubtitles,
    subtitleCandidates,
    subtitleAi,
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

  const initialEntry = opened?.film.items[opened.film.currentIndex];
  const posterTarget = pendingNav ?? (playerState.phase === "loading" && initialEntry
    ? { targetEntryId: initialEntry.entryId, seq: 0 }
    : null);
  const switchPosterUrl = useSwitchPoster({ target: posterTarget, port, sessionId, opened });

  const rootRef = useRef<HTMLElement>(null);
  const { isPointerOriginated, returnFocusToRoot, parkFocusOnRoot } = usePointerFocusReturn(rootRef);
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
    subtitleAi.dialog !== null ||
    qualityFallbackOpen ||
    subtitleFailedOpen;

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
    isPointerOriginated,
    onBeforeHide: parkFocusOnRoot,
  });

  // VWR-B21b: when a pointer interaction with the chrome ends, focus goes back to
  // the picture so playback shortcuts work at once. An open menu/popover keeps
  // focus inside it until it closes; keyboard interaction keeps it on the control.
  const handlePointerInteractionEnd = useCallback(() => {
    if (anyMenuOpen) return;
    returnFocusToRoot();
  }, [anyMenuOpen, returnFocusToRoot]);

  const items = opened?.film.items ?? [];
  const currentIndex = opened?.film.currentIndex ?? 0;
  const currentItem = items[currentIndex];
  // UI-69: the item the window is going to decides, so that the buttons are right during a switch as well.
  const targetIndex = pendingNav ? items.findIndex((item) => item.entryId === pendingNav.targetEntryId) : -1;
  const position = targetIndex < 0 ? currentIndex : targetIndex;
  const hasPrev = position > 0;
  const hasNext = position < items.length - 1;
  // A button that turns off under the focus sends no blur event; the controls would stay on the picture.
  useLayoutEffect(() => {
    if (document.activeElement?.matches(":disabled")) parkFocusOnRoot();
  }, [hasPrev, hasNext, parkFocusOnRoot]);
  const isAudio = currentItem?.category === "audio";
  const regionLabel = isAudio ? zhCN.player.audioRegionLabel : zhCN.player.regionLabel;
  const displayName = opened?.name ?? currentItem?.name ?? regionLabel;
  const hasVideoSize = Boolean(
    currentItem &&
    !isAudio &&
    typeof currentItem.width === "number" &&
    currentItem.width > 0 &&
    typeof currentItem.height === "number" &&
    currentItem.height > 0,
  );
  const baseCapabilities = capabilities ?? opened?.capabilities;
  const isShared = shared ?? opened?.shared ?? false;
  const controlPolicy = resolveViewerControls(
    isShared,
    baseCapabilities,
  );
  const mergedCapabilities = hasVideoSize
    ? controlPolicy.capabilities
    : { ...controlPolicy.capabilities, keepLongEdge: false };
  const hasFullscreen = Boolean(playerPort?.setFullscreen);

  const handleToggleCollapse = useCallback(() => {
    setFilmstripCollapsed((prev) => !prev);
  }, []);

  const chooseSubtitleView = subtitleAi.chooseViewForOpening;
  const handleToggleMenu = useCallback((menu: PlayerMenuKind, tab?: PlayerSettingsTab) => {
    setMoreMenuOpen(false);
    setActiveMenu(menu);
    if (tab) setSettingsTab(tab);
    if (menu === "settings") chooseSubtitleView();
  }, [chooseSubtitleView]);

  const handleDragChange = useCallback(
    (dragging: boolean) => {
      isDraggingRef.current = dragging;
      setIsSeeking(dragging);
    },
    [isDraggingRef],
  );

  // Click on the video surface toggles playback; clicks on controls (step buttons,
  // notices, popovers) are left to their own handlers.
  const handleSurfaceClick = useCallback(
    (event: MouseEvent<HTMLDivElement>) => {
      const target = event.target as HTMLElement;
      if (target.closest("button, a, input, select, textarea, [role='menu'], [role='menuitem'], [role='dialog'], [role='alert'], [role='status'], .mp-player-popover")) return;
      revealControls();
      void togglePlayPause();
    },
    [revealControls, togglePlayPause],
  );

  const handleMoreSelect = useCallback(
    async (action: ViewerHostAction) => {
      const notice = hostActionNotice(action, await triggerHostAction(action));
      if (notice) setActionNotice(notice);
    },
    [triggerHostAction, setActionNotice],
  );

  usePlayerKeyboard({
    playerState,
    // LC-74: the card of an ended session has no menu to close first.
    moreMenuOpen: !sessionClosedCode && moreMenuOpen,
    activeMenu: sessionClosedCode ? null : activeMenu,
    externalDialogOpen: !sessionClosedCode && (externalDialogOpen || subtitleAi.dialog !== null),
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
    return (
      <ViewerClosedCard
        {...(classifyFailure ? openFailureText(classifyFailure(sessionClosedCode)) : {})}
        windowTitle={displayName}
        onClose={() => void closeViewer()}
        port={port}
      />
    );
  }

  const hiddenTabIndex = controlsHidden ? -1 : undefined;
  // FB-11 (GATE-E1): transparent only while video frames are actively
  // rendering; loading/failed/ended/idle paint the opaque media surface.
  const videoTransparent =
    playerState.phase === "playing" ||
    playerState.phase === "paused" ||
    playerState.phase === "buffering" ||
    playerState.phase === "reconnecting";

  return (
    <main
      ref={rootRef}
      className={`mp-viewer-root mp-player-root${controlsHidden ? " mp-player-root--controls-hidden" : ""}`}
      data-video-transparent={videoTransparent ? "true" : "false"}
      aria-label={regionLabel}
      tabIndex={-1}
      data-focus-sink
      onPointerMove={revealControls}
      onPointerUpCapture={handlePointerInteractionEnd}
      onPointerCancelCapture={handlePointerInteractionEnd}
      onFocusCapture={(event) => handleControlsFocusCapture(event.target, rootRef.current)}
      onBlurCapture={(e) => handleControlsBlurCapture(e.relatedTarget, rootRef.current)}
    >
      <div className="mp-viewer-stage mp-player-stage" onClick={handleSurfaceClick}>
        <div className="mp-player-surface" data-testid="player-native-surface" />
        <PlayerLoadingCover
          phase={playerState.phase}
          forcedVisible={pendingNav !== null}
          posterUrl={switchPosterUrl ?? (pendingNav ? null : initialPosterUrl)}
          onCoverHidden={() => playerPort?.notifyCoverHidden?.()}
        />

        {items.length > 1 ? (["prev", "next"] as const).map((direction) => (
          <MediaStepButton
            key={direction}
            direction={direction}
            className={`mp-player-chrome${controlsHidden ? " mp-player-chrome--hidden" : ""}`}
            aria-label={direction === "prev" ? zhCN.player.prevItem : zhCN.player.nextItem}
            disabled={direction === "prev" ? !hasPrev : !hasNext}
            tabIndex={hiddenTabIndex}
            inert={controlsHidden || undefined}
            aria-hidden={controlsHidden || undefined}
            onPointerEnter={handleControlsPointerEnter}
            onPointerLeave={handleControlsPointerLeave}
            onClick={direction === "prev" ? stepPrev : stepNext}
          />
        )) : null}

        <PlayerOverlays
          playerState={playerState}
          recoveredNotice={recoveredNotice}
          actionNotice={actionNotice}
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
          onReconnectStream={() => void reconnectStream()}
          onDismissQualityFallback={() => setQualityFallbackOpen(false)}
          onDismissSubtitleFailed={() => setSubtitleFailedOpen(false)}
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
          subtitleCandidates={subtitleCandidates}
          subtitleAi={subtitleAi}
          shared={isShared}
          onSelectServerSubtitle={(matchId) => void serverSubtitles.load(matchId)}
          onRetryServerSubtitles={() => void serverSubtitles.retry()}
          onSetVolume={(vol, muted) => void setVolume(vol, muted)}
          onUpdateSubtitleStyle={(style) => void updateSubtitleStyle(style)}
        />
      </div>

      {subtitleAi.dialog && subtitleAi.state ? (
        <SubtitleAiDownloadDialog
          ai={subtitleAi}
          parts={subtitleAi.state.parts}
          originRef={subtitleBtnRef}
          onDownload={() => {
            subtitleAi.confirmDownload();
            setSettingsTab("subtitle");
            setActiveMenu("settings");
          }}
        />
      ) : null}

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
          <IconButton
            appearance="overlay"
            label={zhCN.viewer.moreActions}
            className="mp-viewer-icon-btn"
            aria-haspopup="menu"
            aria-expanded={moreMenuOpen}
            tabIndex={hiddenTabIndex}
            onClick={(event) => {
              moreBtnRef.current = event.currentTarget;
              setActiveMenu(null);
              setMoreMenuOpen((prev) => !prev);
            }}
          >
            <Icon name="ellipsis" size={20} />
          </IconButton>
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
          hasPrev={hasPrev}
          hasNext={hasNext}
          showExternalPlayer={controlPolicy.showExternalPlayer}
          onSaveShared={controlPolicy.showSaveShared ? () => void handleMoreSelect("saveShared") : undefined}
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
          onSetVolume={(vol, muted) => void setVolume(vol, muted)}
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
            onToggleCollapse={handleToggleCollapse}
            onSelectEntry={selectEntry}
          />
        </div>
      </div>
    </main>
  );
}
