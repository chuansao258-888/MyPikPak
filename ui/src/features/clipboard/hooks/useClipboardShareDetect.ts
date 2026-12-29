import type { ClipPopupShare } from "../../../domain/clipboard";
import { shareHitKey } from "../../../domain/clipboard";
import { useClipboardFocusDetect } from "./useClipboardFocusDetect";

/** CLIP-1a: window-focus trigger, reads spaced by at least this interval. */
export const CLIPBOARD_SHARE_INTERVAL_MS = 2_000;

interface UseClipboardShareDetectOptions {
  enabled: boolean;
  sessionId: string | null;
  readShare?: (input: { expectedSessionId: string }) => Promise<ClipPopupShare | null>;
  onFound: (hit: ClipPopupShare) => void;
  /** Marks a share hit delivered by the native listener so focus reads skip it. */
  seenKey?: string | null;
  /** Test seam: injectable clock; focus events are observed on the window. */
  now?: () => number;
  intervalMs?: number;
}

/**
 * CLIP-1: on window focus (throttled), ask the desktop for a share-link hit.
 * The prompt fires only for content different from the last shown/dismissed
 * hit; a disabled preference performs zero clipboard reads (CLIP-1c/1d).
 */
export function useClipboardShareDetect({
  enabled,
  sessionId,
  readShare,
  onFound,
  seenKey = null,
  now = () => Date.now(),
  intervalMs = CLIPBOARD_SHARE_INTERVAL_MS,
}: UseClipboardShareDetectOptions) {
  useClipboardFocusDetect({
    enabled,
    sessionId,
    read: readShare,
    onFound,
    fingerprint: shareHitKey,
    seenKey,
    now,
    intervalMs,
  });
}