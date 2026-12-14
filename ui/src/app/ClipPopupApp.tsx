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
    void adapter.load().then(
      (result) => {
        if (cancelled) return;
        if (result) setLoaded(result);
        else setError(true);
      },
      () => { if (!cancelled) setError(true); },
    );
    return () => { cancelled = true; };
  }, [adapter]);

  if (error) {
    return <p className="mp-clip-popup-error" role="alert">无法读取剪贴板链接。</p>;
  }
  if (!loaded) {
    return <p className="mp-clip-popup-loading">{zhCN.clipboard.popupLoading}</p>;
  }
  return (
    <ClipPopupView
      payload={loaded.payload}
      sessionId={loaded.sessionId}
      port={{ createTasks: adapter.createTasks }}
      listFolders={adapter.listFolders}
      onClose={adapter.close}
      onOpenMain={() => { void adapter.openMain().catch(() => undefined); }}
    />
  );
}
