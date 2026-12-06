import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { useClipboardFocusDetect } from "./useClipboardFocusDetect";

/** CLIP-2c: window-focus magnet reads are spaced by at least this interval. */
export const CLIPBOARD_MAGNET_INTERVAL_MS = 2_000;

interface UseClipboardMagnetDetectOptions {
  enabled: boolean;
  sessionId: string | null;
  detectMagnet?: (input: { expectedSessionId: string }) => Promise<ClipboardMagnetHit | null>;
  onFound: (hit: ClipboardMagnetHit) => void;
  /** Test seam: injectable clock; focus events are observed on the window. */
  now?: () => number;
  intervalMs?: number;
}

/**
 * CLIP-2c: on window focus (throttled), ask the desktop for a magnet hit. The
 * desktop owns the preference and its own throttle; this hook only adds the
 * per-fingerprint prompt memory, so an ignored or already-shown link never
 * interrupts again until the session changes.
 */
export function useClipboardMagnetDetect({
  enabled,
  sessionId,
  detectMagnet,
  onFound,
  now = () => Date.now(),
  intervalMs = CLIPBOARD_MAGNET_INTERVAL_MS,
}: UseClipboardMagnetDetectOptions) {
  useClipboardFocusDetect({
    enabled,
    sessionId,
    read: detectMagnet,
    onFound,
    fingerprint: (hit) => hit.fingerprint,
    now,
    intervalMs,
  });
}