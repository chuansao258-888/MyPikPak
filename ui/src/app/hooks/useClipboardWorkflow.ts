import { useCallback, useEffect, useRef, useState } from "react";
import {
  useClipboardShareDetect,
  useExternalMagnetHandoff,
  type ClipboardPort,
} from "../../features/clipboard";
import { shareHitKey, type ClipPopupSaveOrder, type ClipPopupShare, type ClipboardMagnetHit } from "../../domain/clipboard";

export function useClipboardWorkflow({
  enabled,
  sessionId,
  clipboardPort,
  clipboardShare,
  clipboardMagnet,
  canCreateCloud,
  cloudCreateOpen,
  appendCloudGrant,
  onOpenShare,
  onOpenFolder,
  onSaveOrder,
}: {
  enabled: boolean;
  sessionId: string | null;
  clipboardPort?: ClipboardPort;
  clipboardShare: boolean;
  clipboardMagnet: boolean;
  canCreateCloud: boolean;
  /** LNK-2: the next link waits behind the create form, never on top of it. */
  cloudCreateOpen: boolean;
  appendCloudGrant: (grant: { grantId: string; displayName: string; kind?: "magnet" | "url" }) => void;
  onOpenShare?: (input: { shareCode: string; passcode: string | null }) => void;
  onOpenFolder?: (input: { folderId: string | null; folderName: string }) => void;
  onSaveOrder?: (order: ClipPopupSaveOrder) => void;
}) {
  const [clipboardHit, setClipboardHit] = useState<ClipPopupShare | null>(null);
  const [magnetHit, setMagnetHit] = useState<ClipboardMagnetHit | null>(null);
  const onSaveOrderRef = useRef(onSaveOrder);
  onSaveOrderRef.current = onSaveOrder;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  // LC-115 R2: focus read stays as a fallback for shares copied before start/sign-in.
  useClipboardShareDetect({
    enabled: clipboardShare && enabled,
    sessionId,
    readShare: clipboardPort?.readShare,
    seenKey: clipboardHit ? shareHitKey(clipboardHit) : null,
    onFound: setClipboardHit,
  });
  // LC-115 R1: native clipboard listener sends share hits to the focused main window.
  useEffect(() => {
    if (!enabled || !clipboardShare || !sessionId) return;
    return clipboardPort?.subscribeShareHit?.((hit) => {
      queueMicrotask(() => setClipboardHit(hit));
    });
  }, [enabled, clipboardShare, sessionId, clipboardPort]);
  // LC-115: popup 「查看文件」 hands the share to ExternalSharePage in the main window.
  useEffect(() => {
    if (!enabled || !sessionId || !onOpenShare) return;
    return clipboardPort?.subscribeOpenShare?.((input) => {
      queueMicrotask(() => onOpenShare(input));
    });
  }, [enabled, sessionId, clipboardPort, onOpenShare]);
  // LC-115: popup 「查看文件夹」 opens the saved folder in the main window.
  useEffect(() => {
    if (!enabled || !sessionId || !onOpenFolder) return;
    return clipboardPort?.subscribeOpenFolder?.((input) => {
      queueMicrotask(() => onOpenFolder(input));
    });
  }, [enabled, sessionId, clipboardPort, onOpenFolder]);
  // LC-124 R6: popup save orders are queued in Rust until drained in FIFO order.
  // Keep `onSaveOrder` in a ref so re-renders never cancel an in-flight drain.
  useEffect(() => {
    if (!enabled || !sessionId || !clipboardPort?.takeSaveOrders) return;
    const drain = () => {
      void clipboardPort.takeSaveOrders?.({ expectedSessionId: sessionId }).then(
        (orders) => {
          if (sessionIdRef.current !== sessionId) return;
          for (const order of orders) onSaveOrderRef.current?.(order);
        },
        () => undefined,
      );
    };
    const unsubscribe = clipboardPort.subscribeSaveOrder?.(drain);
    drain();
    return () => {
      unsubscribe?.();
    };
  }, [enabled, sessionId, clipboardPort]);
  // R-CLD1: download-link detection moved to the native listener in Rust; the
  // workspace only subscribes to the in-page hit event now.
  useEffect(() => {
    if (!enabled || !clipboardMagnet || !canCreateCloud || !sessionId) return;
    // The native event is always async; defer one microtask so a hit is never
    // swallowed by the same commit's session-reset effect.
    return clipboardPort?.subscribeLinkHit?.((hit) => {
      queueMicrotask(() => setMagnetHit(hit));
    });
  }, [enabled, clipboardMagnet, canCreateCloud, sessionId, clipboardPort]);
  // R-CLD2: summary 「在主窗口查看」 hands popup grants to the create dialog.
  useEffect(() => {
    if (!enabled || !clipboardMagnet || !canCreateCloud || !sessionId) return;
    return clipboardPort?.subscribeOpenCreate?.((hits) => {
      for (const hit of hits) {
        appendCloudGrant({
          grantId: hit.grantId,
          displayName: hit.displayName,
          kind: hit.kind === "magnet" ? "magnet" : "url",
        });
      }
    });
  }, [enabled, clipboardMagnet, canCreateCloud, sessionId, clipboardPort, appendCloudGrant]);
  useExternalMagnetHandoff({
    enabled: enabled && canCreateCloud,
    sessionId,
    busy: magnetHit !== null || cloudCreateOpen,
    takePendingMagnet: clipboardPort?.takePendingMagnet,
    subscribeExternalMagnet: clipboardPort?.subscribeExternalMagnet,
    onHit: setMagnetHit,
  });

  const openClipboardMagnetAdvanced = useCallback(() => {
    if (!magnetHit) return;
    setMagnetHit(null);
    appendCloudGrant({
      grantId: magnetHit.grantId,
      displayName: magnetHit.displayName,
      kind: magnetHit.kind === "magnet" ? "magnet" : "url",
    });
  }, [magnetHit, appendCloudGrant]);

  return {
    clipboardHit,
    setClipboardHit,
    magnetHit,
    setMagnetHit,
    openClipboardMagnetAdvanced,
  };
}
