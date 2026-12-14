import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { ClipboardMagnetHit, ClipboardPort } from "../features/clipboard";
import { callIpc } from "./client";
import { commands, type ClipboardMagnetHitDto } from "./generated/bindings";

/** MAG-1c: the desktop emits this after a warm-start `magnet:` handoff. */
const EXTERNAL_MAGNET_EVENT = "external_magnet_received";

function subscribeExternalMagnet(onReceived: () => void): () => void {
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  try {
    void getCurrentWebviewWindow()
      .listen(EXTERNAL_MAGNET_EVENT, () => {
        if (!cancelled) onReceived();
      })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => undefined);
  } catch {
    // Non-Tauri unit test and preview environments have no webview window.
  }
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export function createClipboardAdapter(): { clipboardPort: ClipboardPort } {
  return {
    clipboardPort: {
      readShare: (input) =>
        callIpc(() => commands.cloudReadClipboardShare(input)).then(
          (dto) => (dto ? { url: dto.url, passcode: dto.passcode ?? null } : null),
        ),
      detectMagnet: (input) =>
        callIpc(() => commands.cloudDetectClipboardMagnet(input)).then(toMagnetHit),
      takePendingMagnet: (input) =>
        callIpc(() => commands.cloudTakePendingMagnet(input)).then(toMagnetHit),
      subscribeExternalMagnet,
    },
  };
}

function toMagnetHit(dto: ClipboardMagnetHitDto | null): ClipboardMagnetHit | null {
  return dto
    ? { kind: dto.kind, grantId: dto.grantId, fingerprint: dto.fingerprint, displayName: dto.displayName }
    : null;
}
