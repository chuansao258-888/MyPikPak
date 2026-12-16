import { useEffect, useMemo, useState } from "react";
import { Button, FeedbackProvider, FeedbackRegion } from "../components";
import { ClipPopupView } from "../features/clipboard";
import type { ClipPopupPayload } from "../domain/clipboard";
import { zhCN } from "../locales/zh-CN";
import { createClipPopupAdapter } from "../ipc/clipboardAdapter";

interface Loaded {
  payload: ClipPopupPayload;
  sessionId: string;
}

/**
 * CLD-POP-5: the `clip-popup-*` window entry. It mounts only the popup surface
 * (session read + popup view) and never builds the workspace hooks. All IPC and
 * Tauri calls stay in the adapter (FE-AC-09).
 * L06: the load-error branch keeps a 关闭 button and Escape closes the window,
 * because it is frameless, always-on-top and absent from the taskbar.
 */
export function ClipPopupApp() {
  return (
    <FeedbackProvider defaultRegion="clip-popup">
      <FeedbackRegion id="clip-popup" />
      <ClipPopupContent />
    </FeedbackProvider>
  );
}

// reuse-ignore: UIF-04 provider wrapper for the clip-popup root, not a copy of BatchConfirmDialog
function ClipPopupContent() {
  const adapter = useMemo(() => createClipPopupAdapter(), []);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    document.documentElement.classList.add("mp-clip-popup-body");
    document.body.classList.add("mp-clip-popup-body");
    return () => {
      document.documentElement.classList.remove("mp-clip-popup-body");
      document.body.classList.remove("mp-clip-popup-body");
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && error) adapter.close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [adapter, error]);

  useEffect(() => {
    let cancelled = false;
    const apply = () => {
      void adapter.load().then(
        (result) => {
          if (cancelled) return;
          if (result) {
            setLoaded(result);
            setError(false);
          } else {
            setError(true);
          }
        },
        () => { if (!cancelled) setError(true); },
      );
    };
    apply();
    // F2: a second >5 group while this summary window is open replaces the
    // stored payload and pings this window instead of building a duplicate.
    const unsubscribe = adapter.subscribePayloadUpdated(apply);
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [adapter]);

  if (error) {
    return (
      <section className="mp-clip-popup mp-clip-popup--error">
        <header className="mp-clip-popup-titlebar" data-tauri-drag-region>
          <strong>{zhCN.clipboard.popupTitle}</strong>
        </header>
        <p className="mp-clip-popup-error" role="alert">{zhCN.clipboard.popupLoadError}</p>
        <div className="mp-clipboard-dialog-actions">
          <Button variant="secondary" className="mp-clip-popup-close" onClick={adapter.close}>
            {zhCN.common.close}
          </Button>
        </div>
      </section>
    );
  }
  if (!loaded) {
    return <p className="mp-clip-popup-loading">{zhCN.clipboard.popupLoading}</p>;
  }
  const payloadKey = loaded.payload.items.map((item) => `${item.kind}:${item.grantId}`).join("|");
  return (
    <ClipPopupView
      key={payloadKey}
      payload={loaded.payload}
      sessionId={loaded.sessionId}
      port={{ createTasks: adapter.createTasks, linkPreview: adapter.linkPreview }}
      listFolders={adapter.listFolders}
      onClose={adapter.close}
      onOpenMain={() => { void adapter.openMain().catch(() => undefined); }}
    />
  );
}
