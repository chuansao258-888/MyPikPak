import type {
  FilmItem,
  OpenedPlayback,
  PlaybackEventDto,
  PlaybackPort,
  PlaybackSessionKey,
} from "../../src/features/viewer";

export type PreviewViewerScenario =
  | "viewer-image-ok"
  | "viewer-load-fail"
  | "viewer-single"
  | "viewer-portrait"
  | "viewer-boundary";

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
  }));
}

export function createSyntheticPlaybackPort(scenario: PreviewViewerScenario): {
  port: PlaybackPort;
  initialEntryId: string;
  portrait: boolean;
} {
  const portrait = scenario === "viewer-portrait";
  const count = scenario === "viewer-single" ? 1 : portrait ? 6 : 16;
  const items = buildItems(count, portrait);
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
      if (failRemaining > 0) {
        failRemaining -= 1;
        throw { code: "network_failed", retry: "manual" };
      }
      const width = portrait ? 3024 : 4032;
      const height = portrait ? 4032 : 3024;
      const item = items[currentIndex]!;
      return {
        blobUrl: makeSyntheticSvgUrl(item.name, 960, portrait ? 1280 : 720, (currentIndex * 37) % 360),
        width,
        height,
      };
    },
    async readThumbnail({ entryId }) {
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
  };

  return {
    port,
    initialEntryId: items[currentIndex]!.entryId,
    portrait,
  };
}

export function createPreviewPlayback(failOpen = false) {
  const opens: { entryId: string; expectedSessionId: string }[] = [];
  return {
    opens,
    async openMedia(input: { entryId: string; expectedSessionId: string }) {
      opens.push(input);
      if (failOpen) {
        throw { code: "media_unavailable", retry: "none" };
      }
      const setup = createSyntheticPlaybackPort("viewer-image-ok");
      return setup.port.open!(input);
    },
    subscribeFeedback() {
      return () => undefined;
    },
  };
}
