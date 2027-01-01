/**
 * SAI-R12/R13 seam: the generated bindings do not carry the workspace commands
 * and feedback kinds of the AI subtitles yet (subtitle-translate, 「Fields」).
 * A command counts as offered only when the generated wrapper exists; until then
 * the settings row stays away. Once the bindings have them, delete this file and
 * call `commands` directly.
 */
import { callIpc } from "./client";
import { commands } from "./commands";

export interface SubtitleAiStorageDto {
  installedBytes: number;
  folder: string;
  busy: boolean;
}

export type SubtitleAiNoticeKind = "continues" | "done" | "failed";

export interface SubtitleAiNotice {
  kind: SubtitleAiNoticeKind;
  runId: string;
}

type Command = (input: Record<string, unknown>) => Promise<unknown>;

function offered(name: string): Command | undefined {
  const value = (commands as unknown as Record<string, unknown>)[name];
  return typeof value === "function" ? (value as Command) : undefined;
}

export function subtitleAiStorageCommands():
  | { read(expectedSessionId: string): Promise<SubtitleAiStorageDto>; remove(expectedSessionId: string): Promise<void> }
  | undefined {
  const parts = offered("subtitleAiParts");
  const remove = offered("subtitleAiPartsDelete");
  if (!parts || !remove) return undefined;
  return {
    read: (expectedSessionId) =>
      callIpc("subtitle_ai_parts", () => parts({ expectedSessionId }) as Promise<SubtitleAiStorageDto>),
    async remove(expectedSessionId) {
      await callIpc("subtitle_ai_parts_delete", () => remove({ expectedSessionId }));
    },
  };
}

export function subtitleAiRunStopCommand():
  | ((input: { runId: string; expectedSessionId: string }) => Promise<void>)
  | undefined {
  const stop = offered("subtitleAiRunStop");
  if (!stop) return undefined;
  return async (input) => {
    await callIpc("subtitle_ai_run_stop", () => stop(input));
  };
}

const NOTICE_KINDS: Record<string, SubtitleAiNoticeKind> = {
  subtitleAiContinues: "continues",
  subtitle_ai_continues: "continues",
  subtitleAiDone: "done",
  subtitle_ai_done: "done",
  subtitleAiFailed: "failed",
  subtitle_ai_failed: "failed",
};

/** A `workspace_feedback` message of an AI subtitle run, or null for every other message. */
export function readSubtitleAiNotice(event: { kind: string }): SubtitleAiNotice | null {
  const kind = NOTICE_KINDS[event.kind];
  const runId = (event as { runId?: unknown }).runId;
  return kind && typeof runId === "string" ? { kind, runId } : null;
}
