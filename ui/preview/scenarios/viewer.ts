import type {
  FilmItem,
  OpenedPlayback,
  PlaybackEventDto,
  PlaybackPort,
  PlaybackSessionKey,
} from "../../src/features/viewer";
import type { PlaybackOpenInput } from "../../src/domain/playback";

// M8-R98b-2 preview seam: the open-outcome feedback event, typed structurally
// (preview must not import src/ipc — FE-AC-09 boundary).
type PreviewOpenOutcomeEvent = {
  kind: "player_window_opened";
  viewerWindowId: string;
  workspaceWindowId: string;
  expectedSessionId: string;
  entryId: string;
  outcomeCode: string;
};

export type PreviewViewerScenario =
  | "viewer-image-ok"
  | "viewer-load-fail"
  | "viewer-single"
  | "viewer-portrait"
  | "viewer-boundary"
  | "viewer-preview-unsupported"
  | "viewer-text-ok"
  | "viewer-text-truncated";

export function makeSyntheticSvgUrl(
  label: string,
  width: number,
  height: number,
  hue = 210,
): string {
  const safeLabel = label.replace(/[<>&"']/g, "");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <defs>
      <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="hsl(${hue}, 65%, 52%)"/>
        <stop offset="100%" stop-color="hsl(${(hue + 45) % 360}, 60%, 34%)"/>
      </linearGradient>
    </defs>
    <rect width="100%" height="100%" fill="url(#g)"/>
    <circle cx="${Math.round(width * 0.72)}" cy="${Math.round(height * 0.28)}" r="${Math.round(Math.min(width, height) * 0.14)}" fill="rgba(255,255,255,0.22)"/>
    <text x="50%" y="50%" dominant-baseline="middle" text-anchor="middle" fill="#ffffff" font-family="sans-serif" font-size="${Math.max(18, Math.round(Math.min(width, height) * 0.06))}">${safeLabel}</text>
  </svg>`;
  if (typeof URL.createObjectURL === "function") {
    return URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  }
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function buildItems(count: number, portrait: boolean): FilmItem[] {
  return Array.from({ length: count }, (_, idx) => ({
    entryId: `img-${idx + 1}`,
    name: portrait ? `竖屏照片_${idx + 1}.jpg` : `风景照片_${idx + 1}.jpg`,
    category: "image",
    sizeBytes: 1_200_000 + idx * 1024,
    width: portrait ? 3024 : 4032,
    height: portrait ? 4032 : 3024,
  }));
}

export function createSyntheticPlaybackPort(
  scenario: PreviewViewerScenario,
  options?: { imageDelayMs?: number },
): {
  port: PlaybackPort;
  initialEntryId: string;
  portrait: boolean;
  initialOpened: OpenedPlayback;
} {
  const isText = scenario === "viewer-text-ok" || scenario === "viewer-text-truncated";
  const portrait = scenario === "viewer-portrait";
  const count = scenario === "viewer-single" ? 1 : portrait ? 6 : 16;
  const items: FilmItem[] = isText
    ? [{
        entryId: "txt-1",
        name: scenario === "viewer-text-truncated" ? "server.log" : "config.json",
        category: "text",
        sizeBytes: scenario === "viewer-text-truncated" ? 3_000_000 : 128,
      }]
    : scenario === "viewer-preview-unsupported"
      ? [
          { entryId: "raw-1", name: "设计稿.psd", category: "image", sizeBytes: 52_428_800 },
          { entryId: "img-1", name: "风景照片_1.jpg", category: "image", sizeBytes: 1_200_000 },
        ]
      : buildItems(count, portrait);
  let currentIndex =
    scenario === "viewer-image-ok"
      ? 2
      : scenario === "viewer-boundary"
        ? items.length - 1
        : 0;
  let generation = 1;
  let keepLongEdge = false;
  let failRemaining = scenario === "viewer-load-fail" ? 1 : 0;
  const listeners = new Set<(event: PlaybackEventDto) => void>();

  const buildOpened = (): OpenedPlayback => {
    const current = items[currentIndex]!;
    return {
      playbackId: "pb-preview-1",
      windowId: "viewer",
      generation,
      entryId: current.entryId,
      name: current.name,
      state: "ready",
      film: {
        items,
        currentIndex,
        truncated: false,
      },
      starred: false,
    };
  };

  const port: PlaybackPort = {
    async open() {
      return buildOpened();
    },
    async control({ action, entryId }) {
      if (action === "step_prev" && currentIndex > 0) {
        currentIndex -= 1;
        generation += 1;
      } else if (action === "step_next" && currentIndex < items.length - 1) {
        currentIndex += 1;
        generation += 1;
      } else if (action === "select" && entryId) {
        const idx = items.findIndex((item) => item.entryId === entryId);
        if (idx < 0) {
          throw { code: "invalid_input", retry: "none" };
        }
        currentIndex = idx;
        generation += 1;
      }
      return buildOpened();
    },
    async close() {
      return { closed: true };
    },
    async requestHostAction({ action }) {
      if (action === "keepLongEdge") {
        keepLongEdge = !keepLongEdge;
        const evt: PlaybackEventDto = {
          playbackId: "pb-preview-1",
          windowId: "viewer",
          generation,
          kind: "keepLongEdge",
          keep: keepLongEdge,
        };
        for (const listener of listeners) listener(evt);
      }
      return {
        accepted: true,
        route: action === "keepLongEdge" ? "viewer" : "workspace",
      };
    },
    subscribeEvents(_key: PlaybackSessionKey, listener: (event: PlaybackEventDto) => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async readImage() {
      if (options?.imageDelayMs && options.imageDelayMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, options.imageDelayMs));
      }
      if (failRemaining > 0) {
        failRemaining -= 1;
        throw { code: "network_failed", retry: "manual" };
      }
      const item = items[currentIndex]!;
      if (scenario === "viewer-preview-unsupported" && item.entryId === "raw-1") {
        throw { code: "preview_unsupported", retry: "none" };
      }
      const width = portrait ? 3024 : 4032;
      const height = portrait ? 4032 : 3024;
      return {
        blobUrl: makeSyntheticSvgUrl(item.name, width, height, (currentIndex * 37) % 360),
        width,
        height,
      };
    },
    async readThumbnail({ entryId }) {
      if (scenario === "viewer-preview-unsupported" && entryId === "raw-1") {
        throw { code: "source_unreadable", retry: "none" };
      }
      const idx = Math.max(0, items.findIndex((i) => i.entryId === entryId));
      return {
        blobUrl: makeSyntheticSvgUrl(String(idx + 1), 184, 112, (idx * 37) % 360),
        byteSize: 4096,
      };
    },
    release(blobUrl: string) {
      if (blobUrl.startsWith("blob:") && typeof URL.revokeObjectURL === "function") {
        URL.revokeObjectURL(blobUrl);
      }
    },
    async readText() {
      if (scenario === "viewer-text-truncated") {
        return {
          text: "2026-11-27 INFO server started\nline 2\nline 3",
          truncated: true,
          encoding: "UTF-8",
        };
      }
      return {
        text: '{"hello":"world","count":2}',
        truncated: false,
        encoding: "UTF-8",
      };
    },
  };

  return {
    port,
    initialEntryId: items[currentIndex]!.entryId,
    portrait,
    initialOpened: buildOpened(),
  };
}

export function createPreviewPlayback(
  failOpen: boolean | "timeout" = false,
  delayMs = 0,
  subtitlePreview = false,
  subtitleNotice?: { kind: "continues" | "done" | "failed"; stopFail?: boolean },
) {
  const opens: PlaybackOpenInput[] = [];
  const defaultAppOpens: { entryId: string; expectedSessionId: string }[] = [];
  // R98b-2 e2e seam: preview has no player host, so it replays the host's
  // open-outcome feedback itself shortly after a successful open.
  const feedbackListeners = new Set<(event: PreviewOpenOutcomeEvent) => void>();
  return {
    opens,
    defaultAppOpens,
    async openMedia(input: PlaybackOpenInput) {
      opens.push(input);
      if (subtitlePreview && !failOpen) {
        const query = new URLSearchParams({ scenario: "player-subtitle-auto", entryId: input.entryId });
        window.open(`/viewer.html?${query}`, "_blank");
      }
      if (delayMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, delayMs));
      }
      if (failOpen === "timeout") {
        throw { code: "playback_open_timeout", retry: "none" };
      }
      if (failOpen) {
        throw { code: "media_unavailable", retry: "none" };
      }
      const setup = createSyntheticPlaybackPort("viewer-image-ok");
      const opened = await setup.port.open!(input);
      setTimeout(() => {
        const event: PreviewOpenOutcomeEvent = {
          kind: "player_window_opened",
          viewerWindowId: opened.windowId,
          workspaceWindowId: "workspace",
          expectedSessionId: input.expectedSessionId,
          entryId: input.entryId,
          outcomeCode: "revealed",
        };
        for (const listener of Array.from(feedbackListeners)) listener(event);
      }, 60);
      return opened;
    },
    async openDefaultApp(input: { entryId: string; expectedSessionId: string }) {
      defaultAppOpens.push(input);
      return { opened: true };
    },
    async stopSubtitleRun(_input: { runId: string; expectedSessionId: string }) {
      if (subtitleNotice?.stopFail) throw { code: "ipc_failed", retry: "manual" };
    },
    subscribeFeedback(expectedSessionId: string, listener: (event: PreviewOpenOutcomeEvent) => void) {
      feedbackListeners.add(listener);
      if (subtitleNotice) {
        setTimeout(() => {
          if (!feedbackListeners.has(listener)) return;
          // The kinds are not in the generated type yet (see ipc/subtitleAiSeam.ts).
          listener({
            kind: { continues: "subtitleAiContinues", done: "subtitleAiDone", failed: "subtitleAiFailed" }[subtitleNotice.kind],
            workspaceWindowId: "workspace",
            expectedSessionId,
            runId: "preview-run-1",
            name: "示例影片.mp4",
          } as unknown as PreviewOpenOutcomeEvent);
        }, 400);
      }
      return () => {
        feedbackListeners.delete(listener);
      };
    },
  };
}
