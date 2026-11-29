const MARK_EVENT = "diag:playback-mark";

export type PlaybackTimelineMark = "click" | "cover_hidden";

/**
 * M8-R98 step 1: debug-only playback start marks. The host prints them to
 * stderr against its own `open_ipc_start` mark; a release host has no listener.
 */
export function sendPlaybackTimelineMark(
  mark: PlaybackTimelineMark,
  markAt = performance.now(),
): void {
  if (!import.meta.env.DEV) return;
  void import("@tauri-apps/api/event")
    .then(({ emit }) => emit(MARK_EVENT, { mark, markAt, sentAt: performance.now() }))
    .catch(() => undefined);
}
