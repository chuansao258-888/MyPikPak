import { useEffect, useMemo, useState } from "react";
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
 */
export function ClipPopupApp() {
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
    return <p className="mp-clip-popup-error" role="alert">无法读取剪贴板链接。</p>;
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
      port={{ createTasks: adapter.createTasks }}
      listFolders={adapter.listFolders}
      onClose={adapter.close}
      onOpenMain={() => { void adapter.openMain().catch(() => undefined); }}
    />
  );
}
