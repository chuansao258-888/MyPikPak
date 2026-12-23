import { useCallback, useEffect, useState } from "react";
import {
  useClipboardShareDetect,
  useExternalMagnetHandoff,
  type ClipboardPort,
} from "../../features/clipboard";
import type { ClipboardMagnetHit, ClipboardShareHit } from "../../domain/clipboard";
import { shareCodeFromMatchedUrl } from "../../domain/clipboard";

export function useClipboardWorkflow({
  enabled,
  sessionId,
  clipboardPort,
  clipboardShare,
  clipboardMagnet,
  canCreateCloud,
  cloudCreateOpen,
  appendCloudGrant,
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
}) {
  const [clipboardHit, setClipboardHit] = useState<ClipboardShareHit | null>(null);
  const [shareCodePrefill, setShareCodePrefill] = useState<{ code: string; passcode: string | null } | null>(null);
  const [magnetHit, setMagnetHit] = useState<ClipboardMagnetHit | null>(null);

  useClipboardShareDetect({
    enabled: clipboardShare && enabled,
    sessionId,
    readShare: clipboardPort?.readShare,
    onFound: setClipboardHit,
  });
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

  const transferClipboardShare = useCallback(() => {
    if (!clipboardHit) return;
    const code = shareCodeFromMatchedUrl(clipboardHit.url);
    setClipboardHit(null);
    if (code) setShareCodePrefill({ code, passcode: clipboardHit.passcode });
  }, [clipboardHit]);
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
    shareCodePrefill,
    setShareCodePrefill,
    magnetHit,
    setMagnetHit,
    transferClipboardShare,
    openClipboardMagnetAdvanced,
  };
}
