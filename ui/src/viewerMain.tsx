import "./components/styles/tokens.css";
import "./components/styles/components/shell.css";
import "./components/styles/components/dialog.css";
import "./components/styles/components/select.css";
import "./components/styles/components/toggle.css";
import "./components/styles/components/slider.css";
import "./components/styles/components/radio.css";
import "./components/styles/features/viewer-filmstrip.css";
import "./components/styles/features/viewer.css";
import { useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { PlayerPage, type PlayerPort } from "./features/player";
import {
  TextReaderPage,
  ViewerPage,
  type PlaybackBootstrapResult,
  type PlaybackPort,
  type ViewerHostAction,
} from "./features/viewer";
import {
  closeCurrentViewerWindow,
  createViewerPlaybackAdapter,
  notifyViewerStageReady,
} from "./ipc/playbackAdapter";
import {
  minimizeCurrentViewerWindow,
  subscribeViewerLifecycleEvents,
  toggleMaximizeCurrentViewerWindow,
} from "./ipc/viewerWindowControls";
import { zhCN } from "./locales/zh-CN";

export interface ViewerBootstrapShellProps {
  bootstrap: () => Promise<PlaybackBootstrapResult>;
  port: PlaybackPort;
  playerPort?: PlayerPort;
  onCloseWindow: () => void;
  onStageReady?: () => Promise<void> | void;
}

export function ViewerBootstrapShell({
  bootstrap,
  port,
  playerPort,
  onCloseWindow,
  onStageReady,
}: ViewerBootstrapShellProps) {
  const [state, setState] = useState<
    | { status: "loading" }
    | {
        status: "ready";
        opened: PlaybackBootstrapResult["opened"];
        expectedSessionId: string;
        capabilities?: Partial<Record<ViewerHostAction, boolean>>;
      }
    | { status: "closed"; code: string }
  >({ status: "loading" });
  const readyOpenRef = useRef<string | null>(null);
  const [mediaCoverReady, setMediaCoverReady] = useState<string | null>(null);

  const runBootstrap = useCallback(
    (isCancelled: () => boolean) => {
      setState({ status: "loading" });
      void bootstrap().then(
        (res) => {
          if (!isCancelled()) {
            setState({
              status: "ready",
              opened: res.opened,
              expectedSessionId: res.expectedSessionId,
              capabilities: res.capabilities,
            });
          }
        },
        (err: unknown) => {
          if (isCancelled()) return;
          const code = (err as { code?: string })?.code ?? "ipc_failed";
          setState({ status: "closed", code });
        },
      );
    },
    [bootstrap],
  );

  useEffect(() => {
    let cancelled = false;
    runBootstrap(() => cancelled);
    const unsubscribe = subscribeViewerLifecycleEvents(
      () => runBootstrap(() => cancelled),
      () => setState({ status: "loading" }),
    );
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [runBootstrap]);

  const isMediaPlayer =
    state.status === "ready" &&
    (() => {
      const cat = state.opened.film.items[state.opened.film.currentIndex]?.category;
      return cat === "video" || cat === "audio";
    })();
  const isTextReader = state.status === "ready"
    && state.opened.film.items[state.opened.film.currentIndex]?.category === "text";
  const markMediaCoverReady = useCallback(() => {
    if (state.status === "ready") {
      setMediaCoverReady(`${state.opened.playbackId}:${state.opened.generation}`);
    }
  }, [state]);

  useEffect(() => {
    if (typeof document === "undefined") return;
    document.documentElement.classList.toggle("mp-player-transparent", isMediaPlayer);
    return () => {
      document.documentElement.classList.remove("mp-player-transparent");
    };
  }, [isMediaPlayer]);

  useEffect(() => {
    if (state.status !== "ready") return;
    const openId = `${state.opened.playbackId}:${state.opened.generation}`;
    if (readyOpenRef.current === openId) return;

    if (isMediaPlayer && mediaCoverReady !== openId) {
      const timeout = window.setTimeout(() => setMediaCoverReady(openId), 250);
      return () => window.clearTimeout(timeout);
    }

    let cancelled = false;
    let secondFrame: number | undefined;
    const firstFrame = requestAnimationFrame(() => {
      secondFrame = requestAnimationFrame(() => {
        if (cancelled || readyOpenRef.current === openId) return;
        readyOpenRef.current = openId;
        void onStageReady?.();
      });
      if (cancelled) cancelAnimationFrame(secondFrame);
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(firstFrame);
      if (secondFrame !== undefined) cancelAnimationFrame(secondFrame);
    };
  }, [isMediaPlayer, mediaCoverReady, onStageReady, state]);

  if (state.status === "loading") {
    return (
      <main className="mp-viewer-root" aria-label={zhCN.viewer.regionLabel}>
        <div className="mp-viewer-stage">
          <p className="mp-viewer-overlay-desc">{zhCN.viewer.bootstrapLoading}</p>
        </div>
      </main>
    );
  }

  if (state.status === "closed") {
    const isSessionClosed = state.code === "session_changed" || state.code === "stale_session";
    return (
      <main className="mp-viewer-root" aria-label={zhCN.viewer.regionLabel}>
        <div className="mp-viewer-stage">
          <div className="mp-viewer-overlay-card" role="alert">
            <h1 className="mp-viewer-overlay-title">
              {isSessionClosed ? zhCN.viewer.bootstrapClosedTitle : zhCN.viewer.bootstrapFailedTitle}
            </h1>
            <p className="mp-viewer-overlay-desc">
              {isSessionClosed ? zhCN.viewer.bootstrapClosedDesc : zhCN.viewer.bootstrapFailedDesc}
            </p>
            <div className="mp-viewer-overlay-actions">
              <button
                type="button"
                className="mp-viewer-overlay-btn mp-viewer-overlay-btn--primary"
                onClick={onCloseWindow}
              >
                {zhCN.viewer.closeWindow}
              </button>
            </div>
          </div>
        </div>
      </main>
    );
  }

  if (isMediaPlayer) {
    return (
      <PlayerPage
        port={port}
        playerPort={playerPort}
        entryId={state.opened.entryId}
        sessionId={state.expectedSessionId}
        initialOpened={state.opened}
        capabilities={state.capabilities}
        onClose={onCloseWindow}
        onSessionChanged={(err) => {
          const code = (err as { code?: string })?.code ?? "session_changed";
          setState({ status: "closed", code });
        }}
        onLoadingCoverReady={markMediaCoverReady}
      />
    );
  }

  if (isTextReader) {
    return (
      <TextReaderPage
        port={port}
        opened={state.opened}
        sessionId={state.expectedSessionId}
        onClose={onCloseWindow}
      />
    );
  }

  return (
    <ViewerPage
      port={port}
      entryId={state.opened.entryId}
      sessionId={state.expectedSessionId}
      initialOpened={state.opened}
      capabilities={state.capabilities}
      onClose={onCloseWindow}
      onSessionChanged={(err) => {
        const code = (err as { code?: string })?.code ?? "session_changed";
        setState({ status: "closed", code });
      }}
    />
  );
}

if (typeof document !== "undefined") {
  const element = document.getElementById("root");
  if (element) {
    const { port, bootstrap, playerPort } = createViewerPlaybackAdapter();
    const windowPort: PlaybackPort = {
      ...port,
      minimizeWindow: minimizeCurrentViewerWindow,
      toggleMaximizeWindow: toggleMaximizeCurrentViewerWindow,
    };
    createRoot(element).render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={windowPort}
        playerPort={playerPort}
        onCloseWindow={closeCurrentViewerWindow}
        onStageReady={notifyViewerStageReady}
      />,
    );
  }
}
