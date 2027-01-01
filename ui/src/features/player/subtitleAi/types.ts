import type { SubtitleSessionInput } from "../state/types";

/** Contract with the backend: `docs/plans/subtitle-translate.md`, chapter 「Fields」. */
export type SubtitleAiRunStatus =
  | "queued"
  | "listening"
  | "translating"
  | "waiting"
  | "uploading"
  | "done"
  | "stopped"
  | "failed";

export type SubtitleAiRunError = "sound" | "engine" | "upload" | "space" | "battery" | "network";

export interface SubtitleAiRun {
  runId: string;
  status: SubtitleAiRunStatus;
  /** Null until the language is known. */
  sourceLang: string | null;
  targetLang: string;
  doneUntilMs: number;
  /** 0 to 100. */
  percent: number;
  /** A part of the work runs on the processor. */
  slow: boolean;
  fileName: string | null;
  error: SubtitleAiRunError | null;
}

export type SubtitleAiPartId = "listen" | "translate" | "engine";
export type SubtitleAiPartsError = "network" | "space" | "hash" | "folder";

export interface SubtitleAiPart {
  id: SubtitleAiPartId;
  bytes: number;
  present: boolean;
  /** A file the user picked that is not in the list of the app. */
  custom: boolean;
}

export interface SubtitleAiParts {
  status: "checking" | "ready" | "missing" | "downloading" | "failed";
  items: SubtitleAiPart[];
  totalBytes: number;
  missingBytes: number;
  doneBytes: number;
  freeBytes: number;
  folder: string;
  nvidia: boolean;
  error: SubtitleAiPartsError | null;
}

export interface SubtitleAiState {
  /** The language of the last start; the backend remembers it. */
  target: string;
  run: SubtitleAiRun | null;
  parts: SubtitleAiParts;
}

export interface SubtitleAiRequest {
  /** Null lets the engine find the language. */
  sourceLang: string | null;
  targetLang: string;
  ignoreBattery: boolean;
}

/** A folder of the system dialog; the page never sees more than its label. */
export interface SubtitleAiFolder {
  folderGrant: string;
  folder: string;
  freeBytes: number;
}

export interface SubtitleAiPort {
  /** Every message is one whole state; the first one comes at once. */
  subscribe(
    input: SubtitleSessionInput,
    onState: (state: SubtitleAiState) => void,
    onError: (error: unknown) => void,
  ): () => void;
  start(input: SubtitleSessionInput & SubtitleAiRequest): Promise<void>;
  stop(input: SubtitleSessionInput): Promise<void>;
  /** Sends the finished file of the failed run again. */
  retry(input: SubtitleSessionInput): Promise<void>;
  /** `thenStart`: the backend starts this run once the parts are there, also when the player is closed. */
  download(input: SubtitleSessionInput & {
    folderGrant: string | null;
    thenStart: SubtitleAiRequest | null;
  }): Promise<void>;
  cancelDownload(input: SubtitleSessionInput): Promise<void>;
  /** False when the user closed the system dialog; the backend sees from the file which part it is. */
  pickFile(input: SubtitleSessionInput): Promise<{ picked: boolean }>;
  pickFolder(input: SubtitleSessionInput): Promise<SubtitleAiFolder | null>;
}
