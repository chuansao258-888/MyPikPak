import "./components/styles/tokens.css";
import "./components/styles/components/shell.css";
import "./components/styles/components/dialog.css";
import "./components/styles/components/select.css";
import "./components/styles/components/toggle.css";
import "./components/styles/components/slider.css";
import "./components/styles/components/radio.css";
import "./components/styles/features/viewer-filmstrip.css";
import "./components/styles/features/viewer.css";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { PlayerPage, type PlayerPort } from "./features/player";
import { PlayerLoadingCover } from "./features/player/components/PlayerLoadingCover";
import "./components/styles/features/player.css";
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

/** VWR-B17a-3: an opaque `mypikpak-thumb` token, never a URL (VWR-B10). */
const OPAQUE_POSTER_TOKEN = /^[A-Za-z0-9_-]{8,128}$/;

function sanitizePosterToken(value: unknown): string | null {
  return typeof value === "string" && OPAQUE_POSTER_TOKEN.test(value) ? value : null;
}

/** Rebuilds the window-scoped thumbnail URL from the opaque handle. */
function posterUrlFor(handle: string | null): string | null {
  if (!handle) return null;
  const protocol = typeof window !== "undefined" ? window.location.protocol : "http:";
  return protocol === "http:" || protocol === "https:"
    ? `http://mypikpak-thumb.localhost/${handle}`
    : `mypikpak-thumb://localhost/${handle}`;
}

export interface ViewerBootstrapShellProps {
  bootstrap: () => Promise<PlaybackBootstrapResult>;
  port: PlaybackPort;
  playerPort?: PlayerPort;
  onCloseWindow: () => void;
  onStageReady?: (attempt: number) => Promise<void> | void;
  kindHint?: "player" | "media";
  /** VWR-B17 / PV2-P02: this open attempt's reveal token (URL `attempt`,
   * updated by every `viewer:reopen`). */
  initialAttempt?: number;
  /** VWR-B17a-3: opaque early-poster token from the URL or `viewer:reopen`. */
  initialPoster?: string | null;
}

export function ViewerBootstrapShell({
  bootstrap,
  port,
  playerPort,
  onCloseWindow,
  onStageReady,
  kindHint = "media",
  initialAttempt = 0,
  initialPoster = null,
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
  const [attempt, setAttempt] = useState(initialAttempt);
  const [posterHandle, setPosterHandle] = useState<string | null>(() =>
    sanitizePosterToken(initialPoster),
  );
  const announcedAttemptRef = useRef<number | null>(null);
  const bootstrapSeq = useRef(0);
  const initialPosterUrl = posterUrlFor(posterHandle);

  const runBootstrap = useCallback(
    (isCancelled: () => boolean) => {
      const seq = ++bootstrapSeq.current;
      setState({ status: "loading" });
      void bootstrap().then(
        (res) => {
          if (!isCancelled() && seq === bootstrapSeq.current) {
            setState({
              status: "ready",
              opened: res.opened,
              expectedSessionId: res.expectedSessionId,
              capabilities: res.capabilities,
            });
          }
        },
        (err: unknown) => {
          if (isCancelled() || seq !== bootstrapSeq.current) return;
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
      (reopenAttempt) => {
        // PV2-P02: a reopen is a new attempt; readiness de-dup keys on it.
        setAttempt(reopenAttempt);
        runBootstrap(() => cancelled);
      },
      () => setState({ status: "loading" }),
    );
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [runBootstrap]);

  // VWR-B17a-3: the warm-reopen event carries the same opaque poster token as
  // the cold URL. A reset clears it so a different entry never shows a stale
  // thumbnail.
  useEffect(() => {
    let cancelled = false;
    let unlistenReopen: (() => void) | undefined;
    let unlistenReset: (() => void) | undefined;
    try {
      const win = getCurrentWebviewWindow();
      void win
        .listen("viewer:reopen", (event) => {
          const payload = event.payload as { poster?: unknown } | null;
          if (!cancelled) setPosterHandle(sanitizePosterToken(payload?.poster));
        })
        .then((unlisten) => {
          if (cancelled) unlisten();
          else unlistenReopen = unlisten;
        })
        .catch(() => undefined);
      void win
        .listen("viewer:reset", () => {
          if (!cancelled) setPosterHandle(null);
        })
        .then((unlisten) => {
          if (cancelled) unlisten();
          else unlistenReset = unlisten;
        })
        .catch(() => undefined);
    } catch {
      // Non-Tauri unit test environments have no current webview window.
    }
    return () => {
      cancelled = true;
      unlistenReopen?.();
      unlistenReset?.();
    };
  }, []);

  const isMediaPlayer =
    state.status === "ready" &&
    (() => {
      const cat = state.opened.film.items[state.opened.film.currentIndex]?.category;
      return cat === "video" || cat === "audio";
    })();
  const isTextReader = state.status === "ready"
    && state.opened.film.items[state.opened.film.currentIndex]?.category === "text";
  useEffect(() => {
    if (typeof document === "undefined") return;
    document.documentElement.classList.toggle("mp-player-transparent", isMediaPlayer);
    return () => {
      document.documentElement.classList.remove("mp-player-transparent");
    };
  }, [isMediaPlayer]);

  // VWR-B17 / PV2-P02 readiness: exactly one `playback_viewer_ready` per open
  // attempt, announced after the double rAF of the painted shell (a hidden
  // player window uses the next task instead; VWR-B17a-2). A player window
  // already painted the loading cover while bootstrap is still loading;
  // image/text keep waiting for the ready content (M8-R95).
  useEffect(() => {
    const paintedForSignal =
      kindHint === "player" ? state.status !== "closed" : state.status === "ready";
    if (!paintedForSignal) return;
    const openAttempt = attempt;
    if (announcedAttemptRef.current === openAttempt) return;

    let cancelled = false;
    const announce = () => {
      if (cancelled || announcedAttemptRef.current === openAttempt) return;
      announcedAttemptRef.current = openAttempt;
      void onStageReady?.(openAttempt);
    };
    // VWR-B17a-2: hidden WebView2 windows throttle requestAnimationFrame to
    // ~1 fps, which delayed a warm player reopen by up to the 1.5 s fallback.
    // A player window has already painted its loading cover, so signal
    // readiness on the next task instead of waiting for frames.
    if (kindHint === "player" && typeof document !== "undefined" && document.hidden) {
      const timer = window.setTimeout(announce, 0);
      return () => {
        cancelled = true;
        window.clearTimeout(timer);
      };
    }
    let secondFrame: number | undefined;
    const firstFrame = requestAnimationFrame(() => {
      secondFrame = requestAnimationFrame(announce);
      if (cancelled && secondFrame !== undefined) cancelAnimationFrame(secondFrame);
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(firstFrame);
      if (secondFrame !== undefined) cancelAnimationFrame(secondFrame);
    };
  }, [kindHint, onStageReady, state, attempt]);

  if (state.status === "loading") {
    if (kindHint === "player") {
      return (
        <main className="mp-viewer-root mp-player-root" aria-label={zhCN.viewer.regionLabel}>
          <div className="mp-viewer-stage mp-player-stage">
            <PlayerLoadingCover phase="loading" posterUrl={initialPosterUrl} />
          </div>
        </main>
      );
    }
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
        initialPosterUrl={initialPosterUrl}
        capabilities={state.capabilities}
        onClose={onCloseWindow}
        onSessionChanged={(err) => {
          const code = (err as { code?: string })?.code ?? "session_changed";
          setState({ status: "closed", code });
        }}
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
        onSessionChanged={(err) => {
          const code = (err as { code?: string })?.code ?? "session_changed";
          setState({ status: "closed", code });
        }}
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
    const params = new URLSearchParams(window.location.search);
    createRoot(element).render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={windowPort}
        playerPort={playerPort}
        onCloseWindow={closeCurrentViewerWindow}
        onStageReady={notifyViewerStageReady}
        kindHint={params.get("kind") === "player" ? "player" : "media"}
        initialAttempt={Number(params.get("attempt")) || 0}
        initialPoster={sanitizePosterToken(params.get("poster"))}
      />,
    );
  }
}
