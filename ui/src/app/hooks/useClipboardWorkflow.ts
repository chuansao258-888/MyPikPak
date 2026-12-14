import { useCallback, useState } from "react";
import {
  useClipboardMagnetDetect,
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
  appendCloudGrant,
}: {
  enabled: boolean;
  sessionId: string | null;
  clipboardPort?: ClipboardPort;
  clipboardShare: boolean;
  clipboardMagnet: boolean;
  canCreateCloud: boolean;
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
  useClipboardMagnetDetect({
    enabled: clipboardMagnet && enabled && canCreateCloud,
    sessionId,
    detectMagnet: clipboardPort?.detectMagnet,
    onFound: setMagnetHit,
  });
  useExternalMagnetHandoff({
    enabled: enabled && canCreateCloud,
    sessionId,
    takePendingMagnet: clipboardPort?.takePendingMagnet,
    subscribeExternalMagnet: clipboardPort?.subscribeExternalMagnet,
    onHit: (hit) => appendCloudGrant({ grantId: hit.grantId, displayName: hit.displayName, kind: "magnet" }),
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
