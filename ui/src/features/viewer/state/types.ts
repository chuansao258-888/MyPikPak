import type { PlaybackOpenInput } from "../../../domain/playback";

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
  | "openDefaultApp"
  | "unpackTar"
  | "saveShared"
  | "keepLongEdge";

export type ViewerLoadStatus = "loading" | "ready" | "failed" | "unsupported";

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
  /** `noPreview` (LC-57): the window shows a card and requests nothing. */
  category: "image" | "video" | "audio" | "text" | "noPreview";
  width?: number | null;
  height?: number | null;
  sizeBytes?: number | null;
  modifiedAt?: string | null;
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
  volume?: number;
  muted?: boolean;
  errorCode?: string;
  film: FilmQueue;
  resumeFromMs?: number | null;
  starred?: boolean;
  shared?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
}

export interface PlaybackEventDto {
  playbackId: string;
  windowId: string;
  generation: number;
  kind: "state" | "failed" | "ended" | "host_action" | "keepLongEdge" | "filmChanged"
    | "subtitleAutoSelected" | "subtitleCandidatesChanged";
  state?: PlaybackStatus;
  keep?: boolean;
  film?: FilmQueue;
  errorCode?: string;
  message?: string;
}

export interface PlaybackImageResult {
  blobUrl: string;
  width: number;
  height: number;
  byteSize?: number;
}

export interface PlaybackThumbnailResult {
  blobUrl: string;
  byteSize?: number;
}

export interface PlaybackTextResult {
  text: string;
  truncated: boolean;
  encoding: string;
}

export interface PlaybackBootstrapResult {
  opened: OpenedPlayback;
  expectedSessionId: string;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
  shared?: boolean;
}

export interface PlaybackPort {
  open?(input: PlaybackOpenInput): Promise<OpenedPlayback>;
  bootstrap?(): Promise<PlaybackBootstrapResult>;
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
  closeWindow?(): Promise<void>;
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
    onError?: (error: unknown) => void,
  ): () => void;
  readImage(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<PlaybackImageResult>;
  prefetchImage?(input: {
    key: PlaybackSessionKey;
    entryId: string;
    expectedSessionId: string;
  }): Promise<PlaybackImageResult>;
  readThumbnail(input: {
    key: PlaybackSessionKey;
    entryId: string;
    expectedSessionId?: string;
    large?: boolean;
  }): Promise<PlaybackThumbnailResult>;
  readText?(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<PlaybackTextResult>;
  minimizeWindow?(): Promise<void>;
  toggleMaximizeWindow?(): Promise<void>;
  fitWindow?(input: {
    key: PlaybackSessionKey;
    width: number;
    height: number;
    expectedSessionId: string;
  }): Promise<{ width: number; height: number }>;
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
