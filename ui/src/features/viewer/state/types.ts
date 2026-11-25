export type PlaybackControlAction =
  | "play"
  | "pause"
  | "toggle"
  | "step_prev"
  | "step_next"
  | "select";

export type ViewerHostAction =
  | "share"
  | "star"
  | "details"
  | "download"
  | "move"
  | "copy"
  | "rename"
  | "trash"
  | "keepLongEdge";

export type PlaybackStatus =
  | "loading"
  | "playing"
  | "paused"
  | "buffering"
  | "ended"
  | "failed"
  | "ready";

export interface PlaybackSessionKey {
  playbackId: string;
  windowId: string;
  generation: number;
}

export interface FilmItem {
  entryId: string;
  name: string;
  category: "image" | "video" | "audio";
  sizeBytes?: number | null;
}

export interface FilmQueue {
  items: FilmItem[];
  currentIndex: number;
  truncated?: boolean;
}

export interface OpenedPlayback {
  playbackId: string;
  windowId: string;
  generation: number;
  entryId: string;
  name?: string;
  state: PlaybackStatus;
  errorCode?: string;
  film: FilmQueue;
  resumeFromMs?: number | null;
  starred?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
}

export interface PlaybackEventDto {
  playbackId: string;
  windowId: string;
  generation: number;
  kind: "state" | "failed" | "ended" | "host_action" | "keepLongEdge";
  state?: PlaybackStatus;
  keep?: boolean;
  errorCode?: string;
  message?: string;
}

export interface PlaybackImageResult {
  blobUrl: string;
  width: number;
  height: number;
}

export interface PlaybackThumbnailResult {
  blobUrl: string;
  byteSize?: number;
}

export interface PlaybackPort {
  open(input: { entryId: string; expectedSessionId: string }): Promise<OpenedPlayback>;
  control(input: {
    playbackId: string;
    windowId: string;
    generation: number;
    action: PlaybackControlAction;
    entryId?: string;
    expectedSessionId: string;
  }): Promise<OpenedPlayback>;
  close(input: {
    playbackId: string;
    windowId: string;
    generation: number;
    expectedSessionId: string;
  }): Promise<{ closed: true }>;
  requestHostAction(input: {
    playbackId: string;
    windowId: string;
    generation: number;
    action: ViewerHostAction;
    expectedSessionId: string;
  }): Promise<{ accepted: boolean; route: "viewer" | "workspace" }>;
  subscribeEvents(
    key: PlaybackSessionKey,
    listener: (event: PlaybackEventDto) => void,
  ): () => void;
  readImage(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<PlaybackImageResult>;
  readThumbnail(input: {
    key: PlaybackSessionKey;
    entryId: string;
    expectedSessionId?: string;
  }): Promise<PlaybackThumbnailResult>;
  release?(blobUrl: string): void;
}

export interface ImageTransformState {
  scale: number;
  fitMode: "fit" | "custom";
  rotation: 0 | 90 | 180 | 270;
  panX: number;
  panY: number;
}

export interface ViewerPortError {
  code: string;
  messageKey?: string;
  retry?: "none" | "manual";
}
