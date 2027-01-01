/**
 * SAI player-window port: generated `commands` of the AI subtitles
 * (`docs/plans/subtitle-translate.md`, 「Fields」).
 */
import { Channel } from "@tauri-apps/api/core";
import type { SubtitleAiPort, SubtitleAiState } from "../features/player";
import { callIpc } from "./client";
import { commands } from "./commands";
import type {
  SubtitleAiDownloadInputDto_Deserialize,
  SubtitleAiSessionInputDto_Deserialize,
  SubtitleAiStartInputDto_Deserialize,
  SubtitleAiStateDto_Deserialize,
} from "./generated/bindings";

function sessionBody(input: Parameters<SubtitleAiPort["stop"]>[0]): SubtitleAiSessionInputDto_Deserialize {
  const { key, expectedSessionId } = input;
  return { ...key, expectedSessionId };
}

/** A field that was left out is an empty one. */
function pageState({ run, parts, ...state }: SubtitleAiStateDto_Deserialize): SubtitleAiState {
  return {
    ...state,
    run: run ? { ...run, sourceLang: run.sourceLang ?? null, fileName: run.fileName ?? null, error: run.error ?? null } : null,
    parts: { ...parts, error: parts.error ?? null },
  };
}

export function createSubtitleAiPort(setSessionId?: (expectedSessionId: string) => void): SubtitleAiPort {
  return {
    subscribe(input, onState, onError) {
      let live = true;
      const channel = new Channel<SubtitleAiStateDto_Deserialize>((state) => {
        if (live) onState(pageState(state));
      });
      setSessionId?.(input.expectedSessionId);
      void callIpc("subtitle_ai_subscribe", () => commands.subtitleAiSubscribe(sessionBody(input), channel)).catch((error) => {
        if (live) onError(error);
      });
      return () => {
        live = false;
        channel.onmessage = () => {};
      };
    },
    start: async (input) => {
      setSessionId?.(input.expectedSessionId);
      const body: SubtitleAiStartInputDto_Deserialize = {
        ...sessionBody(input),
        sourceLang: input.sourceLang,
        targetLang: input.targetLang,
        ignoreBattery: input.ignoreBattery,
      };
      await callIpc("subtitle_ai_start", () => commands.subtitleAiStart(body));
    },
    stop: async (input) => {
      setSessionId?.(input.expectedSessionId);
      await callIpc("subtitle_ai_stop", () => commands.subtitleAiStop(sessionBody(input)));
    },
    retry: async (input) => {
      setSessionId?.(input.expectedSessionId);
      await callIpc("subtitle_ai_retry", () => commands.subtitleAiRetry(sessionBody(input)));
    },
    download: async (input) => {
      setSessionId?.(input.expectedSessionId);
      const body: SubtitleAiDownloadInputDto_Deserialize = {
        ...sessionBody(input),
        folderGrant: input.folderGrant,
        thenStart: input.thenStart,
      };
      await callIpc("subtitle_ai_download", () => commands.subtitleAiDownload(body));
    },
    cancelDownload: async (input) => {
      setSessionId?.(input.expectedSessionId);
      await callIpc("subtitle_ai_download_cancel", () => commands.subtitleAiDownloadCancel(sessionBody(input)));
    },
    pickFile: (input) => {
      setSessionId?.(input.expectedSessionId);
      return callIpc("subtitle_ai_pick_file", () => commands.subtitleAiPickFile(sessionBody(input)));
    },
    pickFolder: (input) => {
      setSessionId?.(input.expectedSessionId);
      return callIpc("subtitle_ai_pick_folder", () => commands.subtitleAiPickFolder(sessionBody(input)));
    },
  };
}
