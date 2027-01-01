import type {
  ExternalPlayer,
  PlaybackRate,
  PlayerEvent,
  PlayerPort,
  PlayerState,
} from "../../src/features/player";
import type {
  FilmItem,
  OpenedPlayback,
  PlaybackEventDto,
  PlaybackPort,
  PlaybackSessionKey,
} from "../../src/features/viewer";
import {
  createSyntheticSubtitleAi,
  isSubtitleAiScenario,
  SUBTITLE_AI_SCENARIOS,
  type PreviewSubtitleAiScenario,
} from "./playerSubtitleAi";
import { makeSyntheticSvgUrl } from "./viewer";

export type PreviewPlayerScenario =
  | "player-landscape-playing"
  | "player-portrait-paused"
  | "player-resume"
  | "player-quality"
  | "player-rate"
  | "player-subtitle-tab"
  | "player-subtitle-auto"
  | "player-server-subtitles"
  | "player-server-subtitles-empty"
  | "player-server-subtitles-error"
  | "player-sound-tab"
  | "player-link-expired"
  | "player-reconnecting"
  | "player-quality-fallback"
  | "player-subtitle-failed"
  | "player-external-confirm"
  | "player-controls-hidden"
  | "player-fullscreen"
  | "player-loading"
  | "player-open-fade"
  | "player-switch"
  | "player-single"
  | PreviewSubtitleAiScenario;

export const PLAYER_SCENARIOS: readonly PreviewPlayerScenario[] = [
  "player-landscape-playing",
  "player-portrait-paused",
  "player-resume",
  "player-quality",
  "player-rate",
  "player-subtitle-tab",
  "player-subtitle-auto",
  "player-server-subtitles",
  "player-server-subtitles-empty",
  "player-server-subtitles-error",
  "player-sound-tab",
  "player-link-expired",
  "player-reconnecting",
  "player-quality-fallback",
  "player-subtitle-failed",
  "player-external-confirm",
  "player-controls-hidden",
  "player-fullscreen",
  "player-loading",
  "player-open-fade",
  "player-switch",
  "player-single",
  ...SUBTITLE_AI_SCENARIOS,
];

export function isPlayerScenario(value: string | null): value is PreviewPlayerScenario {
  return value !== null && (PLAYER_SCENARIOS as readonly string[]).includes(value);
}

function buildVideoItems(count: number, portrait: boolean): FilmItem[] {
  return Array.from({ length: count }, (_, idx) => ({
    entryId: `vid-${idx + 1}`,
    name: portrait ? `竖屏视频_${idx + 1}.mp4` : `展览记录_${idx + 1}.mp4`,
    category: "video",
    sizeBytes: 475_000_000 + idx * 12_000_000,
  }));
}

export function createSyntheticPlayerPorts(scenario: PreviewPlayerScenario, entryId?: string): {
  playbackPort: PlaybackPort;
  playerPort: PlayerPort;
  initialOpened: OpenedPlayback;
  initialPlayerState: PlayerState;
  portrait: boolean;
} {
  const portrait = scenario === "player-portrait-paused";
  const items = buildVideoItems(scenario === "player-single" ? 1 : portrait ? 6 : 12, portrait);
  if (entryId) items[0] = { ...items[0]!, entryId };
  let currentIndex = 0;
  let generation = 1;
  let keepLongEdge = false;

  const isExpired = scenario === "player-link-expired";
  const isReconnecting = scenario === "player-reconnecting";
  const isResume = scenario === "player-resume";
  // VWR-B17: player-open-fade keeps the R96c loading phase and starts after
  // a delay, proving the first paint is the cover and the cover fades on
  // loading→started.
  const isLoading = scenario === "player-loading" || scenario === "player-open-fade";
  const isSwitch = scenario === "player-switch";

  let state: PlayerState = {
    phase: isExpired ? "failed" : isReconnecting ? "reconnecting" : isLoading ? "loading" : portrait ? "paused" : "playing",
    positionMs: portrait ? 0 : 198_000,
    durationMs: portrait ? 245_000 : 4_344_000,
    variantId: "720p",
    variants: [
      { id: "original", label: "Original", selectable: scenario !== "player-quality" ? true : false },
      { id: "720p", label: "P720", selectable: true },
      { id: "480p", label: "P480", selectable: true },
    ],
    rate: "R1_0",
    volume: 80,
    muted: false,
    fullscreen: scenario === "player-fullscreen",
    tracks: [
      { trackId: "aud-1", kind: "audio", label: "中文音轨 (AAC)", language: "zh", embedded: true },
      { trackId: "aud-2", kind: "audio", label: "English (AAC)", language: "en", embedded: true },
      { trackId: "sub-1", kind: "subtitle", label: "简体中文.srt", language: "zh", embedded: true },
    ],
    audioTrackId: "aud-1",
    subtitleTrackId: undefined,
    resumeFromMs: isResume ? 198_000 : null,
    failureKind: isExpired ? "link_expired" : undefined,
  };

  const externalPlayers: ExternalPlayer[] = [
    { id: "potplayer", name: "PotPlayer" },
    { id: "vlc", name: "VLC media player" },
  ];

  const playbackListeners = new Set<(event: PlaybackEventDto) => void>();
  const playerListeners = new Set<(event: PlayerEvent) => void>();

  const buildOpened = (): OpenedPlayback => {
    const item = items[currentIndex]!;
    return {
      playbackId: "pb-player-1",
      windowId: "viewer",
      generation,
      entryId: item.entryId,
      name: item.name,
      state: state.phase === "reconnecting" ? "loading" : state.phase,
      errorCode: state.failureKind,
      film: { items, currentIndex, truncated: false },
      resumeFromMs: state.resumeFromMs,
      starred: false,
    };
  };

  const playbackPort: PlaybackPort = {
    async open() {
      return buildOpened();
    },
    async control({ action, entryId }) {
      if (action === "play") {
        state = { ...state, phase: "playing" };
      } else if (action === "pause") {
        state = { ...state, phase: "paused" };
      } else if (action === "toggle") {
        state = { ...state, phase: state.phase === "playing" ? "paused" : "playing" };
      } else if (action === "step_prev" && currentIndex > 0) {
        currentIndex -= 1;
        generation += 1;
        state = { ...state, positionMs: 0, phase: isSwitch ? "loading" : "playing" };
      } else if (action === "step_next" && currentIndex < items.length - 1) {
        currentIndex += 1;
        generation += 1;
        state = { ...state, positionMs: 0, phase: isSwitch ? "loading" : "playing" };
      } else if (action === "select" && entryId) {
        const idx = items.findIndex((i) => i.entryId === entryId);
        if (idx >= 0) {
          currentIndex = idx;
          generation += 1;
          state = { ...state, positionMs: 0, phase: isSwitch ? "loading" : "playing" };
        }
      }
      if (isSwitch && (action === "step_prev" || action === "step_next" || action === "select")) {
        const switchedGeneration = generation;
        await new Promise((resolve) => setTimeout(resolve, 150));
        setTimeout(() => {
          state = { ...state, phase: "playing" };
          for (const l of playerListeners) {
            l({
              kind: "state",
              playbackId: "pb-player-1",
              windowId: "viewer",
              generation: switchedGeneration,
              phase: "playing",
              positionMs: 0,
              durationMs: state.durationMs,
            });
          }
        }, 200);
      }
      return buildOpened();
    },
    async close() {
      return { closed: true };
    },
    async requestHostAction({ action }) {
      if (action === "keepLongEdge") {
        keepLongEdge = !keepLongEdge;
        for (const l of playbackListeners) {
          l({ playbackId: "pb-player-1", windowId: "viewer", generation, kind: "keepLongEdge", keep: keepLongEdge });
        }
      }
      return { accepted: true, route: action === "keepLongEdge" ? "viewer" : "workspace" };
    },
    subscribeEvents(_key: PlaybackSessionKey, listener: (event: PlaybackEventDto) => void) {
      playbackListeners.add(listener);
      return () => playbackListeners.delete(listener);
    },
    async readImage() {
      throw { code: "invalid_input" };
    },
    async readThumbnail({ entryId }) {
      const idx = Math.max(0, items.findIndex((i) => i.entryId === entryId));
      return {
        blobUrl: makeSyntheticSvgUrl(String(idx + 1), 184, 112, (idx * 47) % 360),
        byteSize: 4096,
      };
    },
    release(blobUrl: string) {
      if (blobUrl.startsWith("blob:") && typeof URL.revokeObjectURL === "function") {
        URL.revokeObjectURL(blobUrl);
      }
    },
  };

  const playerPort: PlayerPort = {
    getInitialState() {
      return state;
    },
    async seek({ positionMs }) {
      state = { ...state, positionMs };
      return { positionMs };
    },
    async setRate({ rate }: { key: PlaybackSessionKey; rate: PlaybackRate; expectedSessionId: string }) {
      state = { ...state, rate };
      return { rate };
    },
    async setVolume({ volume, muted }) {
      state = { ...state, volume, muted };
      return { volume, muted };
    },
    async switchVariant({ variantId }) {
      if (scenario === "player-quality-fallback") {
        return { variantId: state.variantId, fellBack: true };
      }
      state = { ...state, variantId };
      return { variantId };
    },
    async selectTrack({ kind, trackId }) {
      if (kind === "subtitle" && scenario === "player-subtitle-failed") {
        throw { code: "subtitle_unavailable" };
      }
      if (kind === "audio") {
        state = { ...state, audioTrackId: trackId ?? undefined };
      } else {
        state = { ...state, subtitleTrackId: trackId ?? undefined };
      }
      return { trackId: trackId ?? undefined };
    },
    async pickSubtitle() {
      if (scenario === "player-subtitle-failed") {
        throw { code: "subtitle_unavailable" };
      }
      const trackId = `sub-local-${Date.now()}`;
      const track = { trackId, kind: "subtitle" as const, label: "本地字幕.srt", embedded: false };
      state = { ...state, tracks: [...state.tracks, track], subtitleTrackId: trackId };
      return { grantId: "grant-1", fileName: "本地字幕.srt", trackId };
    },
    async refreshStream() {
      generation += 1;
      state = { ...state, phase: "playing", failureKind: undefined };
      return { ...buildOpened(), playerState: state };
    },
    async listExternalPlayers() {
      return externalPlayers;
    },
    async launchExternal() {
      return { launched: true };
    },
    subscribePlayerEvents(_key, listener) {
      playerListeners.add(listener);
      return () => playerListeners.delete(listener);
    },
    async setFullscreen({ fullscreen }) {
      state = { ...state, fullscreen };
      return { fullscreen };
    },
  };

  if (scenario === "player-open-fade") {
    // VWR-B17: the first frame arrives a moment after the open; the cover
    // must fade out on that loading→started transition.
    setTimeout(() => {
      state = { ...state, phase: "playing" };
      for (const l of playerListeners) {
        l({
          kind: "state",
          playbackId: "pb-player-1",
          windowId: "viewer",
          generation,
          phase: "playing",
          positionMs: 0,
          durationMs: state.durationMs,
        });
      }
    }, 300);
  }

  const aiScenario = isSubtitleAiScenario(scenario);
  const subtitleAi = createSyntheticSubtitleAi(aiScenario ? scenario : "player-ai-ready");
  playerPort.subtitleAi = subtitleAi.port;

  if (scenario === "player-subtitle-auto" || aiScenario) {
    let selection: string | null = aiScenario && subtitleAi.hasLines() ? "ai:zh" : null;
    let origin: "auto" | "user" = selection ? "user" : "auto";
    performance.mark("preview-first-frame");
    setTimeout(() => {
      if (origin !== "auto") return;
      selection = "embedded:sub-1";
      state = { ...state, subtitleTrackId: "sub-1" };
      performance.mark("preview-subtitle-auto-selected");
      for (const listener of playbackListeners) {
        listener({ playbackId: "pb-player-1", windowId: "viewer", generation, kind: "subtitleAutoSelected" });
      }
    }, 25);
    playerPort.subtitleCandidates = async () => ({
      origin,
      groups: [
        ...(aiScenario && subtitleAi.hasLines() ? [{
          source: "ai" as const,
          items: [
            { candidateId: "ai:zh", label: "AI 字幕", lang: "zh", forced: false,
              selected: selection === "ai:zh", notice: null },
          ],
        }] : []),
        {
          source: "embedded",
          items: [
            {
              candidateId: "embedded:sub-1",
              label: "简体中文.srt",
              lang: "zh",
              forced: false,
              selected: selection === "embedded:sub-1",
              notice: null,
            },
          ],
        },
        {
          source: "cloud",
          items: [
            { candidateId: "cloud:exact-utf8", label: "展览记录_1.srt", lang: null, forced: false,
              selected: selection === "cloud:exact-utf8", notice: null },
            { candidateId: "cloud:exact-gb18030", label: "展览记录_1.vtt", lang: null, forced: false,
              selected: selection === "cloud:exact-gb18030", notice: null },
            {
              candidateId: "cloud:sub-cloud",
              label: "展览记录_1.chs.srt",
              lang: null,
              forced: false,
              selected: selection === "cloud:sub-cloud",
              notice: "字幕文件超过 2 MB",
            },
          ],
        },
        {
          source: "server",
          items: [
            {
              candidateId: "server:match-1",
              label: "展览记录_1.简体.ass",
              lang: null,
              forced: false,
              selected: selection === "server:match-1",
              notice: null,
            },
          ],
        },
        { source: "local", items: [] },
      ],
    });
    playerPort.selectSubtitleCandidate = async ({ candidateId }) => {
      origin = "user";
      selection = candidateId;
      state = {
        ...state,
        subtitleTrackId: candidateId === null
          ? undefined
          : state.tracks.find((track) => `embedded:${track.trackId}` === candidateId)?.trackId,
      };
    };
  }

  if (scenario.startsWith("player-server-subtitles")) {
    playerPort.listServerSubtitles = async () => {
      if (scenario === "player-server-subtitles-error") throw { code: "network_failed" };
      if (scenario === "player-server-subtitles-empty") return [];
      return [
        { matchId: "match-1", name: "展览记录_1.简体", ext: "ass" },
        { matchId: "match-2", name: "展览记录_1.双语", ext: "srt" },
      ];
    };
    playerPort.loadServerSubtitle = async ({ matchId }) => {
      const trackId = `sub-server-${matchId}`;
      const fileName = "在线字幕.ass";
      const track = { trackId, kind: "subtitle" as const, label: fileName, embedded: false };
      state = { ...state, tracks: [...state.tracks, track], subtitleTrackId: trackId };
      return { grantId: trackId, fileName, trackId };
    };
  }

  return {
    playbackPort,
    playerPort,
    initialOpened: buildOpened(),
    initialPlayerState: state,
    portrait,
  };
}
