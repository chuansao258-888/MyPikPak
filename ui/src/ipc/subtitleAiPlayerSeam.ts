/**
 * SAI seam of the player window: the generated bindings do not carry the AI
 * subtitle commands yet (`docs/plans/subtitle-translate.md`, 「Fields」). The port
 * exists only when every wrapper below does; until then 「AI 翻译」 stays hidden.
 * Once the bindings have them, call `commands` directly here and drop `offered`.
 */
import { Channel } from "@tauri-apps/api/core";
import type { SubtitleAiFolder, SubtitleAiPort, SubtitleAiState } from "../features/player";
import { callIpc } from "./client";
import { commands } from "./commands";

type Command = (input: Record<string, unknown>, channel?: Channel<SubtitleAiState>) => Promise<unknown>;

const WRAPPERS = [
  "subtitleAiSubscribe",
  "subtitleAiStart",
  "subtitleAiStop",
  "subtitleAiRetry",
  "subtitleAiDownload",
  "subtitleAiDownloadCancel",
  "subtitleAiPickFile",
  "subtitleAiPickFolder",
] as const;
type Wrapper = (typeof WRAPPERS)[number];

function offered(name: Wrapper): Command | undefined {
  const value = (commands as unknown as Record<string, unknown>)[name];
  return typeof value === "function" ? (value as Command) : undefined;
}

export function createSubtitleAiPort(setSessionId?: (expectedSessionId: string) => void): SubtitleAiPort | undefined {
  if (WRAPPERS.some((name) => !offered(name))) return undefined;

  const send = <T>(name: Wrapper, input: Parameters<SubtitleAiPort["stop"]>[0], channel?: Channel<SubtitleAiState>) => {
    const { key, expectedSessionId, ...fields } = input;
    const body = { ...key, expectedSessionId, ...fields };
    const wrapper = offered(name)!;
    setSessionId?.(expectedSessionId);
    return (channel ? wrapper(body, channel) : wrapper(body)) as Promise<T>;
  };

  return {
    subscribe(input, onState, onError) {
      let live = true;
      const channel = new Channel<SubtitleAiState>((state) => {
        if (live) onState(state);
      });
      void callIpc("subtitle_ai_subscribe", () => send<unknown>("subtitleAiSubscribe", input, channel)).catch((error) => {
        if (live) onError(error);
      });
      return () => {
        live = false;
        channel.onmessage = () => {};
      };
    },
    start: async (input) => { await callIpc("subtitle_ai_start", () => send<unknown>("subtitleAiStart", input)); },
    stop: async (input) => { await callIpc("subtitle_ai_stop", () => send<unknown>("subtitleAiStop", input)); },
    retry: async (input) => { await callIpc("subtitle_ai_retry", () => send<unknown>("subtitleAiRetry", input)); },
    download: async (input) => { await callIpc("subtitle_ai_download", () => send<unknown>("subtitleAiDownload", input)); },
    cancelDownload: async (input) => {
      await callIpc("subtitle_ai_download_cancel", () => send<unknown>("subtitleAiDownloadCancel", input));
    },
    pickFile: (input) => callIpc("subtitle_ai_pick_file", () => send<{ picked: boolean }>("subtitleAiPickFile", input)),
    pickFolder: (input) =>
      callIpc("subtitle_ai_pick_folder", () => send<SubtitleAiFolder | null>("subtitleAiPickFolder", input)),
  };
}
