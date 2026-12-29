import { useEffect, useMemo, useState } from "react";
import { Button, FeedbackProvider, FeedbackRegion, InlineNotice } from "../components";
import { useReloadGuard, useShortcut } from "../components/shortcuts";
import { ClipPopupView } from "../features/clipboard";
import { useCloudTarget } from "../features/cloud-downloads";
import type { ClipPopupPayload } from "../domain/clipboard";
import { zhCN } from "../locales/zh-CN";
import { createClipPopupAdapter } from "../ipc/clipboardAdapter";

interface Loaded {
  payload: ClipPopupPayload;
  sessionId: string;
  accountKey: string;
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
    <FeedbackProvider defaultRegion="clip-popup" dismissLabel={zhCN.common.close}>
      <FeedbackRegion id="clip-popup" />
      <ClipPopupContent />
    </FeedbackProvider>
  );
}

// reuse-ignore: UIF-04 provider wrapper for the clip-popup root, not a copy of BatchConfirmDialog
function ClipPopupContent() {
  useReloadGuard();
  const adapter = useMemo(() => createClipPopupAdapter(), []);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [error, setError] = useState(false);
  // LNK-4: the remembered folder per account, kept in step with the main
  // window through localStorage and the `storage` event.
  const cloudTarget = useCloudTarget(loaded?.accountKey ?? null);
  const { verifyTarget } = cloudTarget;

  useEffect(() => {
    document.documentElement.classList.add("mp-clip-popup-body");
    document.body.classList.add("mp-clip-popup-body");
    return () => {
      document.documentElement.classList.remove("mp-clip-popup-body");
      document.body.classList.remove("mp-clip-popup-body");
    };
  }, []);

  useShortcut("clip-popup.escape", "Escape", () => { adapter.close(); }, { scope: "window", enabled: error, preventDefault: false });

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

  // LNK-4/F8: one background listing when the card opens with a remembered folder.
  useEffect(() => {
    if (!loaded) return;
    verifyTarget(adapter.listFolders, loaded.sessionId);
  }, [loaded, adapter, verifyTarget]);

  const sharePort = useMemo(
    () => ({
      openShare: adapter.openShare,
      saveShare: adapter.saveShare,
      viewShare: adapter.viewShare,
    }),
    [adapter],
  );

  if (error) {
    return (
      <section className="mp-clip-popup mp-clip-popup--error">
        <header className="mp-clip-popup-titlebar" data-tauri-drag-region>
          <strong>{zhCN.clipboard.popupTitle}</strong>
        </header>
        <InlineNotice tone="error" message={zhCN.clipboard.popupLoadError} />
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
  const payloadKey = loaded.payload.share
    ? `share:${loaded.payload.share.grantId}`
    : loaded.payload.items.map((item) => `${item.kind}:${item.grantId}`).join("|");
  return (
    <ClipPopupView
      key={payloadKey}
      payload={loaded.payload}
      sessionId={loaded.sessionId}
      port={{ createTasks: adapter.createTasks, linkPreview: adapter.linkPreview }}
      sharePort={sharePort}
      target={cloudTarget.target}
      onTargetChange={cloudTarget.setTarget}
      listFolders={adapter.listFolders}
      onClose={adapter.close}
      onOpenMain={() => { void adapter.openMain().catch(() => undefined); }}
      onOpenFolder={(folderId, folderName) => {
        void adapter.openFolder({ folderId, folderName }).catch(() => undefined);
      }}
      onHandOver={adapter.handOver}
    />
  );
}
