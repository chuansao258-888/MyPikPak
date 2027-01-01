import { act, fireEvent, screen } from "@testing-library/react";
import { vi } from "vitest";
import type {
  PlayerPageProps,
  PlayerPort,
  PlayerState,
  SubtitleAiPort,
  SubtitleAiRun,
  SubtitleAiState,
} from "../../../src/features/player";
import type { OpenedPlayback, PlaybackPort } from "../../../src/features/viewer";

const GB = 1024 ** 3;

export const RUN: SubtitleAiRun = {
  runId: "run-1", status: "translating", sourceLang: "ja", targetLang: "zh",
  doneUntilMs: 2_530_000, percent: 36, slow: false, fileName: null, error: null,
};

export function aiState(
  parts: Partial<SubtitleAiState["parts"]> = {},
  run: Partial<SubtitleAiRun> | null = null,
): SubtitleAiState {
  const present = (parts.status ?? "ready") === "ready";
  return {
    target: "zh",
    run: run && { ...RUN, ...run },
    parts: {
      status: "ready",
      items: [
        { id: "listen", bytes: 1.5 * GB, present, custom: false },
        { id: "translate", bytes: 4.8 * GB, present, custom: false },
        { id: "engine", bytes: 0.7 * GB, present, custom: false },
      ],
      totalBytes: 7 * GB,
      missingBytes: present ? 0 : 7 * GB,
      doneBytes: present ? 7 * GB : 0,
      freeBytes: 100 * GB,
      folder: "D:\\models",
      nvidia: true,
      error: null,
      ...parts,
    },
  };
}

export const gigabytes = (value: number) => value * GB;

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

/** Props of the player on a port whose AI calls never answer unless the test says so. */
export function subtitleAiPlayer(initial: SubtitleAiState | null, overrides: Partial<SubtitleAiPort> = {}, shared = false) {
  const opened: OpenedPlayback = {
    playbackId: "pb-1", windowId: "viewer-1", generation: 1, entryId: "e-1", name: "movie.mp4", state: "paused", shared,
    film: {
      items: [
        { entryId: "e-1", name: "movie.mp4", category: "video" },
        { entryId: "e-2", name: "next.mp4", category: "video" },
      ],
      currentIndex: 0,
    },
  };
  const next: OpenedPlayback = {
    ...opened, generation: 2, entryId: "e-2", name: "next.mp4", film: { ...opened.film, currentIndex: 1 },
  };
  const state: PlayerState = {
    phase: "paused", positionMs: 0, durationMs: 7_200_000, variantId: "720p",
    variants: [{ id: "720p", label: "P720", selectable: true }],
    rate: "R1_0", volume: 80, muted: false, tracks: [],
  };
  const listeners = new Set<(state: SubtitleAiState) => void>();
  const connection: { fail?: (error: unknown) => void } = {};
  const never = () => new Promise<never>(() => undefined);
  const ai = {
    subscribe: vi.fn<SubtitleAiPort["subscribe"]>((_input, onState, onError) => {
      connection.fail = onError;
      listeners.add(onState);
      if (initial) onState(initial);
      return () => { listeners.delete(onState); };
    }),
    start: vi.fn<SubtitleAiPort["start"]>(never),
    stop: vi.fn<SubtitleAiPort["stop"]>(never),
    retry: vi.fn<SubtitleAiPort["retry"]>(never),
    download: vi.fn<SubtitleAiPort["download"]>(never),
    cancelDownload: vi.fn<SubtitleAiPort["cancelDownload"]>(never),
    pickFile: vi.fn<SubtitleAiPort["pickFile"]>(never),
    pickFolder: vi.fn<SubtitleAiPort["pickFolder"]>(never),
    ...overrides,
  };
  const playbackPort: PlaybackPort = {
    control: vi.fn(async () => next),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  };
  const playerPort: PlayerPort = {
    getInitialState: () => state,
    seek: async ({ positionMs }) => ({ positionMs }),
    setRate: async ({ rate }) => ({ rate }),
    setVolume: async ({ volume, muted }) => ({ volume, muted }),
    switchVariant: async ({ variantId }) => ({ variantId }),
    selectTrack: async ({ trackId }) => ({ trackId: trackId ?? undefined }),
    pickSubtitle: async () => null,
    refreshStream: async () => opened,
    listExternalPlayers: async () => [],
    launchExternal: async () => ({ launched: true }),
    subtitleAi: ai,
  };
  const props: PlayerPageProps = { port: playbackPort, playerPort, entryId: "e-1", sessionId: "s1", initialOpened: opened };
  return {
    props,
    ai,
    push: (value: SubtitleAiState) => act(() => { for (const listener of [...listeners]) listener(value); }),
    loseConnection: () => act(async () => { connection.fail?.({ code: "ipc_failed" }); }),
  };
}

export function openAiPanel() {
  fireEvent.click(screen.getByRole("button", { name: "字幕" }));
  fireEvent.click(screen.getByRole("button", { name: "AI 翻译" }));
  return screen.getByRole("group", { name: "AI 翻译" });
}
