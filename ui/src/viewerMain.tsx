import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import {
  ViewerPage,
  type PlaybackBootstrapResult,
  type PlaybackPort,
  type ViewerHostAction,
} from "./features/viewer";
import { closeCurrentViewerWindow, createViewerPlaybackAdapter } from "./ipc/playbackAdapter";
import { zhCN } from "./locales/zh-CN";
import "./components/styles/tokens.css";
import "./components/styles/features/viewer.css";

export interface ViewerBootstrapShellProps {
  bootstrap: () => Promise<PlaybackBootstrapResult>;
  port: PlaybackPort;
  onCloseWindow: () => void;
}

export function ViewerBootstrapShell({
  bootstrap,
  port,
  onCloseWindow,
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

  useEffect(() => {
    let cancelled = false;
    void bootstrap().then(
      (res) => {
        if (!cancelled) {
          setState({
            status: "ready",
            opened: res.opened,
            expectedSessionId: res.expectedSessionId,
            capabilities: res.capabilities,
          });
        }
      },
      (err: unknown) => {
        if (cancelled) return;
        const code = (err as { code?: string })?.code ?? "ipc_failed";
        setState({ status: "closed", code });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [bootstrap]);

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
    const { port, bootstrap } = createViewerPlaybackAdapter();
    createRoot(element).render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={closeCurrentViewerWindow}
      />,
    );
  }
}
