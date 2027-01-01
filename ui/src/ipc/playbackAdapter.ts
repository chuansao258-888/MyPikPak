import { Channel } from "@tauri-apps/api/core";
import type {
  FilmQueue,
  OpenedPlayback,
  PlaybackBootstrapResult,
  PlaybackControlAction,
  PlaybackEventDto,
  PlaybackPort,
  PlaybackSessionKey,
  PlaybackStatus,
  ViewerHostAction,
} from "../features/viewer";
import type { PlaybackOpenInput } from "../domain/playback";
import {
  createPlaybackEventMultiplexer,
  createPlayerPort,
  createPlayerStateCache,
} from "./playerAdapter";
import { callIpc, hasCapability, ipcError } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto, type OpenedPlaybackDto_Deserialize, type OpenedPlaybackDto_Serialize, type PlaybackControlActionDto, type PlaybackEventKind, type PlaybackPhase, type ViewerHostAction as IpcViewerHostAction, type ViewerHostActionNameDto, type WorkspaceFeedbackDto_Deserialize } from "./generated/bindings";
import { subtitleAiRunStopCommand } from "./subtitleAiSeam";

export const IMAGE_LOAD_TIMEOUT_MS = 15_000;

function mapPhase(phase: PlaybackPhase | undefined): PlaybackStatus {
  if (!phase) return "loading";
  if (typeof phase === "object" && "failed" in phase) return "failed";
  switch (phase) {
    case "loading":
    case "reconnecting":
      return "loading";
    case "playing":
      return "playing";
    case "paused":
      return "paused";
    case "buffering":
      return "buffering";
    case "ended":
      return "ended";
  }
}

export function mapFilmQueueDto(
  film: OpenedPlaybackDto_Serialize["film"] | OpenedPlaybackDto_Deserialize["film"],
): FilmQueue {
  return {
    items: film.items.map((item) => ({
      entryId: item.entryId,
      name: item.entryName,
      category: item.category,
      width: item.width ?? null,
      height: item.height ?? null,
      sizeBytes: item.sizeBytes ?? null,
      modifiedAt: item.modifiedAt ?? null,
    })),
    currentIndex: film.index,
    truncated: film.truncated,
  };
}

export function mapOpenedPlayback(
  dto: OpenedPlaybackDto_Serialize | OpenedPlaybackDto_Deserialize,
): OpenedPlayback {
  const current = dto.film.items[dto.film.index];
  return {
    playbackId: dto.playbackId,
    windowId: dto.windowId,
    generation: dto.generation,
    entryId: current?.entryId ?? "",
    name: current?.entryName,
    state: mapPhase(dto.state.phase),
    volume: dto.state.volume,
    muted: dto.state.muted,
    film: mapFilmQueueDto(dto.film),
    resumeFromMs: dto.resumeFromMs ?? null,
  };
}

function mapControlAction(action: PlaybackControlAction, entryId?: string): PlaybackControlActionDto {
  if (action === "select") {
    return { kind: "select", entryId: entryId ?? "" };
  }
  return { kind: action };
}

export function mapUiHostActionToIpc(
  action: ViewerHostAction,
  keepLongEdgeValue = true,
): IpcViewerHostAction {
  switch (action) {
    case "details":
      return "showDetails";
    case "download":
      return "downloadToDevice";
    case "trash":
      return "moveToTrash";
    case "keepLongEdge":
      return { keepLongEdge: keepLongEdgeValue };
    default:
      return action;
  }
}

export function mapIpcHostActionToUi(action: IpcViewerHostAction): ViewerHostAction {
  if (typeof action === "object" && "keepLongEdge" in action) {
    return "keepLongEdge";
  }
  switch (action) {
    case "showDetails":
      return "details";
    case "downloadToDevice":
      return "download";
    case "moveToTrash":
      return "trash";
    default:
      return action;
  }
}

function errorCodeFromPhase(phase: PlaybackPhase | undefined): string | undefined {
  if (typeof phase !== "object" || phase === null || !("failed" in phase)) return undefined;
  switch (phase.failed) {
    case "linkExpired":
      return "link_expired";
    case "networkFailed":
      return "network_failed";
    case "mediaUnavailable":
      return "media_unavailable";
    case "subtitleUnavailable":
      return "subtitle_unavailable";
    case "qualityFallback":
      return "quality_fallback";
    default:
      return undefined;
  }
}

export function mapPlaybackEventKind(
  kind: PlaybackEventKind,
  state?: { phase: PlaybackPhase } | null,
): Pick<PlaybackEventDto, "kind" | "state" | "keep" | "errorCode"> {
  if (typeof kind === "object" && "keepLongEdge" in kind && kind.keepLongEdge) {
    return { kind: "keepLongEdge", keep: kind.keepLongEdge.keep };
  }
  if (typeof kind === "object" && "subtitleAutoSelected" in kind) {
    return { kind: "subtitleAutoSelected" };
  }
  switch (kind) {
    case "failed": {
      const errorCode = errorCodeFromPhase(state?.phase);
      return { kind: "failed", state: "failed", ...(errorCode ? { errorCode } : {}) };
    }
    case "closed":
      return { kind: "ended", state: "ended" };
    case "buffering":
      return { kind: "state", state: "buffering" };
    case "filmChanged":
      return { kind: "filmChanged" };
    case "subtitleCandidatesChanged":
      return { kind: "subtitleCandidatesChanged" };
    case "stateChanged":
    case "positionTick":
    case "tracksChanged": {
      const mapped = mapPhase(state?.phase);
      const errorCode = mapped === "failed" ? errorCodeFromPhase(state?.phase) : undefined;
      return { kind: "state", state: mapped, ...(errorCode ? { errorCode } : {}) };
    }
  }
}

function loadImageDimensions(
  url: string,
  timeoutMs = IMAGE_LOAD_TIMEOUT_MS,
): Promise<{ width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      img.onload = null;
      img.onerror = null;
      reject(ipcError("media_unavailable", "viewer.loadFailedTitle", "manual"));
    }, timeoutMs);

    img.onload = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({ width: img.naturalWidth, height: img.naturalHeight });
    };
    img.onerror = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(ipcError("media_unavailable", "viewer.loadFailedTitle", "manual"));
    };
    img.src = url;
  });
}

export interface CreateViewerPlaybackAdapterOptions {
  loadImage?: (url: string) => Promise<{ width: number; height: number }>;
}

const ALL_VIEWER_HOST_ACTIONS: readonly ViewerHostAction[] = [
  "share",
  "star",
  "details",
  "download",
  "move",
  "copy",
  "rename",
  "trash",
  "openDefaultApp",
  "unpackTar",
  "saveShared",
  "keepLongEdge",
];

function mapHostActionNameToUi(name: ViewerHostActionNameDto): ViewerHostAction {
  switch (name) {
    case "showDetails":
      return "details";
    case "downloadToDevice":
      return "download";
    case "moveToTrash":
      return "trash";
    default:
      return name;
  }
}

export function mapHostActionsToCapabilities(
  hostActions: readonly ViewerHostActionNameDto[],
): Partial<Record<ViewerHostAction, boolean>> {
  const allowed = new Set(hostActions.map(mapHostActionNameToUi));
  allowed.add("keepLongEdge");
  const capabilities: Partial<Record<ViewerHostAction, boolean>> = {};
  for (const action of ALL_VIEWER_HOST_ACTIONS) {
    capabilities[action] = allowed.has(action);
  }
  return capabilities;
}

export function createViewerPlaybackAdapter(options: CreateViewerPlaybackAdapterOptions = {}) {
  const loadDimensions = options.loadImage ?? loadImageDimensions;
  let activeSessionId = "";
  let keepLongEdgeState = false;
  const multiplexer = createPlaybackEventMultiplexer(() => activeSessionId);
  const stateCache = createPlayerStateCache(4);

  const releaseUrl = (url: string, expectedSessionId = activeSessionId) => {
    if (!url || !expectedSessionId) return;
    void callIpc("playback_release_media", () => commands.playbackReleaseMedia({ url, expectedSessionId })).catch(() => undefined);
  };

  const bootstrap = async (): Promise<PlaybackBootstrapResult> => {
    const res = await callIpc("playback_bootstrap", () => commands.playbackBootstrap());
    activeSessionId = res.expectedSessionId;
    stateCache.setFromOpened(res.opened);
    return {
      opened: { ...mapOpenedPlayback(res.opened), shared: Boolean(res.shared) },
      expectedSessionId: res.expectedSessionId,
      capabilities: mapHostActionsToCapabilities(res.hostActions),
      shared: Boolean(res.shared),
    };
  };

  const port: PlaybackPort = {
    bootstrap,
    async control(input) {
      activeSessionId = input.expectedSessionId;
      const dto = await callIpc("playback_control", () =>
        commands.playbackControl({
          playbackId: input.playbackId,
          windowId: input.windowId,
          generation: input.generation,
          action: mapControlAction(input.action, input.entryId),
          expectedSessionId: input.expectedSessionId,
        }));
      stateCache.setFromOpened(dto);
      return mapOpenedPlayback(dto);
    },
    async close(input) {
      activeSessionId = input.expectedSessionId;
      const res = await callIpc("playback_close", () => commands.playbackClose(input));
      return { closed: Boolean(res.closed) as true };
    },
    closeWindow: closeCurrentViewerWindow,
    async requestHostAction(input) {
      activeSessionId = input.expectedSessionId;
      const nextKeep = !keepLongEdgeState;
      const res = await callIpc("playback_request_host_action", () =>
        commands.playbackRequestHostAction({
          playbackId: input.playbackId,
          windowId: input.windowId,
          generation: input.generation,
          action: mapUiHostActionToIpc(input.action, nextKeep),
          expectedSessionId: input.expectedSessionId,
        }));
      if (res.accepted && input.action === "keepLongEdge") {
        keepLongEdgeState = nextKeep;
      }
      return res;
    },
    subscribeEvents(
      key: PlaybackSessionKey,
      listener: (event: PlaybackEventDto) => void,
      onError?: (error: unknown) => void,
    ) {
      return multiplexer.subscribe(
        key,
        (raw) => {
          const mapped = mapPlaybackEventKind(raw.kind, raw.state);
          if (mapped.kind === "keepLongEdge" && typeof mapped.keep === "boolean") {
            keepLongEdgeState = mapped.keep;
          }
          listener({
            playbackId: raw.playbackId,
            windowId: raw.windowId,
            generation: raw.generation,
            ...mapped,
            ...(raw.film ? { film: mapFilmQueueDto(raw.film) } : {}),
          });
        },
        onError,
      );
    },
    async readImage({ key, expectedSessionId }) {
      activeSessionId = expectedSessionId;
      const { url, byteSize } = await callIpc("playback_read_image", () => commands.playbackReadImage({ ...key, expectedSessionId }));
      try {
        const { width, height } = await loadDimensions(url);
        return { blobUrl: url, width, height, ...(byteSize != null ? { byteSize } : {}) };
      } catch (err) {
        releaseUrl(url, expectedSessionId);
        throw err;
      }
    },
    async prefetchImage({ key, entryId, expectedSessionId }) {
      activeSessionId = expectedSessionId;
      const { url, byteSize } = await callIpc("playback_read_image", () =>
        commands.playbackReadImage({ ...key, entryId, expectedSessionId }));
      try {
        const { width, height } = await loadDimensions(url);
        return { blobUrl: url, width, height, ...(byteSize != null ? { byteSize } : {}) };
      } catch (err) {
        releaseUrl(url, expectedSessionId);
        throw err;
      }
    },
    async readThumbnail({ key, entryId, expectedSessionId, large }) {
      const sid = expectedSessionId ?? activeSessionId;
      activeSessionId = sid;
      const { url, byteSize } = await callIpc("playback_read_thumbnail", () =>
        commands.playbackReadThumbnail({
          ...key,
          entryId,
          expectedSessionId: sid,
          ...(large ? { large: true } : {}),
        }));
      return { blobUrl: url, ...(byteSize != null ? { byteSize } : {}) };
    },
    async readText({ key, expectedSessionId }) {
      activeSessionId = expectedSessionId;
      return callIpc("playback_read_text", () => commands.playbackReadText({ ...key, expectedSessionId }));
    },
    async fitWindow({ key, width, height, expectedSessionId }) {
      activeSessionId = expectedSessionId;
      return callIpc("playback_fit_window", () => commands.playbackFitWindow({ ...key, width, height, expectedSessionId }));
    },
    release(blobUrl: string) {
      releaseUrl(blobUrl);
    },
  };

  const playerPort = createPlayerPort({
    multiplexer,
    stateCache,
    setSessionId: (sid) => {
      activeSessionId = sid;
    },
    mapOpened: mapOpenedPlayback,
  });

  return {
    port,
    bootstrap,
    playerPort,
  };
}

export async function notifyViewerStageReady(attempt: number): Promise<void> {
  // PV2-P02: echo the open attempt's reveal token; the host ignores a ready
  // carrying any other token.
  await callIpc("playback_viewer_ready", () => commands.playbackViewerReady({ attempt }));
}

export async function closeCurrentViewerWindow(): Promise<void> {
  await callIpc("playback_close_window", () => commands.playbackCloseWindow()).catch(() => undefined);
}

export type WorkspaceFeedbackEvent = WorkspaceFeedbackDto_Deserialize;

export interface WorkspacePlaybackPort {
  openMedia(input: PlaybackOpenInput): Promise<OpenedPlayback>;
  openDefaultApp(input: { entryId: string; expectedSessionId: string }): Promise<{ opened: boolean }>;
  /** SAI-R12: absent while the backend does not offer it. */
  stopSubtitleRun?(input: { runId: string; expectedSessionId: string }): Promise<void>;
  subscribeFeedback(
    expectedSessionId: string,
    listener: (event: WorkspaceFeedbackEvent) => void,
    onError?: (error: unknown) => void,
  ): () => void;
}

export function createWorkspacePlaybackAdapter(capabilities: CapabilitySnapshotDto): {
  canOpenMedia: boolean;
  workspacePlayback?: WorkspacePlaybackPort;
} {
  const canOpenMedia = hasCapability(capabilities, "media.stream.resolve");

  if (!canOpenMedia) {
    return { canOpenMedia: false };
  }

  const stopSubtitleRun = subtitleAiRunStopCommand();

  return {
    canOpenMedia: true,
    workspacePlayback: {
      ...(stopSubtitleRun ? { stopSubtitleRun } : {}),
      async openMedia(input) {
        const dto = await callIpc("playback_open", () => commands.playbackOpen(input));
        return mapOpenedPlayback(dto);
      },
      async openDefaultApp(input) {
        return callIpc("media_open_default_app", () => commands.mediaOpenDefaultApp(input));
      },
      subscribeFeedback(expectedSessionId, listener, onError) {
        let unsubscribed = false;
        const channel = new Channel<WorkspaceFeedbackDto_Deserialize>((event) => {
          if (unsubscribed || event.expectedSessionId !== expectedSessionId) return;
          listener(event);
        });
        void callIpc("workspace_feedback", () => commands.workspaceFeedback({ expectedSessionId }, channel)).catch((err) => {
          if (!unsubscribed) {
            onError?.(err);
          }
        });
        return () => {
          unsubscribed = true;
          channel.onmessage = () => {};
        };
      },
    },
  };
}
