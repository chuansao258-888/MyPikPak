import { useCallback, useEffect, useRef, useState } from "react";
import { Icon, IconButton } from "./components";
import { PlayerPage, type PlayerPort } from "./features/player";
import { PlayerLoadingCover } from "./features/player/components/PlayerLoadingCover";
import {
  TextReaderPage,
  ViewerPage,
  ViewerWindowTopBar,
  type PlaybackBootstrapResult,
  type PlaybackPort,
  type ViewerHostAction,
} from "./features/viewer";
import { subscribeViewerLifecycleEvents } from "./ipc/viewerWindowControls";
import { zhCN } from "./locales/zh-CN";

/** VWR-B17a-3: an opaque `mypikpak-thumb` token, never a URL (VWR-B10). */
const OPAQUE_POSTER_TOKEN = /^[A-Za-z0-9_-]{8,128}$/;

export function sanitizePosterToken(value: unknown): string | null {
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
  /** VWR-B22a: the entry name the early local-index probe already knows (VWR-B17a-1). */
  initialTitle?: string | null;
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
  initialTitle = null,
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
  // VWR-B22b-R2: the close suppression is attempt-scoped — only this attempt's
  // ready/announce is suppressed; `viewer:reset`/`viewer:reopen` clear it so a
  // warm window handed a NEW attempt signals immediately, without the 1.5 s
  // host fallback. The ref mirrors the state for idempotency inside handlers.
  const [closingAttempt, setClosingAttempt] = useState<number | null>(null);
  const closingAttemptRef = useRef<number | null>(null);
  const [posterHandle, setPosterHandle] = useState<string | null>(() =>
    sanitizePosterToken(initialPoster),
  );
  // VWR-B22a: live bar title; a reopen replaces it, an unknown name shows empty.
  const [title, setTitle] = useState(initialTitle ?? "");
  const announcedAttemptRef = useRef<number | null>(null);
  const bootstrapSeq = useRef(0);
  const initialPosterUrl = posterUrlFor(posterHandle);

  useEffect(() => {
    const suppressNativeContextMenu = (event: MouseEvent) => {
      const target = event.target;
      if (target instanceof HTMLElement && (target.isContentEditable || target.closest("input, textarea"))) {
        return;
      }
      event.preventDefault();
    };
    document.addEventListener("contextmenu", suppressNativeContextMenu);
    return () => document.removeEventListener("contextmenu", suppressNativeContextMenu);
  }, []);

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
      (reopenAttempt, reopenPoster, reopenName) => {
        // PV2-P02 / VWR-B17a-3: a reopen is a new attempt and may carry a new opaque poster token.
        // VWR-B22b-R2: a new attempt is not under the close suppression.
        closingAttemptRef.current = null;
        setClosingAttempt(null);
        setAttempt(reopenAttempt);
        setPosterHandle(sanitizePosterToken(reopenPoster));
        setTitle(typeof reopenName === "string" ? reopenName : "");
        runBootstrap(() => cancelled);
      },
      () => {
        // VWR-B22b-R2: the window went back to the warm pool; the closed
        // attempt's suppression ends with it.
        closingAttemptRef.current = null;
        setClosingAttempt(null);
        setPosterHandle(null);
        setTitle("");
        setState({ status: "loading" });
      },
    );
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [runBootstrap]);

  const requestClose = useCallback(() => {
    // VWR-B22b: the pending open is cancelled (its result can no longer start
    // playback), the reveal signal is dropped, and the window closes at once.
    // VWR-B22b-R2/R4: the suppression belongs to THIS attempt only, and a
    // repeat close for the same attempt is a no-op (idempotent).
    if (closingAttemptRef.current === attempt) return;
    closingAttemptRef.current = attempt;
    bootstrapSeq.current += 1;
    setClosingAttempt(attempt);
    void onCloseWindow();
  }, [attempt, onCloseWindow]);

  useEffect(() => {
    if (kindHint !== "player" || state.status !== "loading") return undefined;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      requestClose();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [kindHint, state.status, requestClose]);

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
    if (closingAttempt === attempt) return;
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
  }, [closingAttempt, kindHint, onStageReady, state, attempt]);

  if (state.status === "loading") {
    if (kindHint === "player") {
      // VWR-B22a: the window bar is painted from the first frame, so the window
      // can be closed while the stream is still resolving. Same child order as
      // PlayerPage keeps the bar node in place at hand-off (VWR-B22c).
      return (
        <main className="mp-viewer-root mp-player-root" aria-label={zhCN.viewer.regionLabel}>
          <div className="mp-viewer-stage mp-player-stage">
            <PlayerLoadingCover phase="loading" posterUrl={initialPosterUrl} />
          </div>
          <div className="mp-viewer-top-reveal" aria-hidden="true" />
          <ViewerWindowTopBar
            title={title}
            className="mp-player-topbar mp-player-chrome"
            onClose={requestClose}
            onMinimize={() => void port.minimizeWindow?.().catch(() => undefined)}
            onToggleMaximize={() => void port.toggleMaximizeWindow?.().catch(() => undefined)}
            extraActions={
              // VWR-B22-R3: the same actions area as PlayerPage, so the
              // hand-off shows no visual change; the menu is unknown (no
              // capabilities yet) until bootstrap resolves, so it is disabled.
              <IconButton
                appearance="overlay"
                label={zhCN.viewer.moreActions}
                className="mp-viewer-icon-btn"
                aria-haspopup="menu"
                aria-expanded={false}
                disabled
              >
                <Icon name="ellipsis" size={20} />
              </IconButton>
            }
          />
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
                onClick={requestClose}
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
