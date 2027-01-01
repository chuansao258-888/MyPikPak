/**
 * SAI-R12: a `workspace_feedback` message of an AI subtitle run.
 */
import type {
  WorkspaceFeedbackDto_Deserialize,
  WorkspaceFeedbackKindDto,
} from "./generated/bindings";

export type SubtitleAiNoticeKind = "continues" | "done" | "failed";

export interface SubtitleAiNotice {
  kind: SubtitleAiNoticeKind;
  runId: string;
}

const NOTICE_KINDS: Partial<Record<WorkspaceFeedbackKindDto, SubtitleAiNoticeKind>> = {
  subtitleAiContinues: "continues",
  subtitleAiDone: "done",
  subtitleAiFailed: "failed",
};

/** A `workspace_feedback` message of an AI subtitle run, or null for every other message. */
export function readSubtitleAiNotice(
  event: Pick<WorkspaceFeedbackDto_Deserialize, "kind" | "runId">,
): SubtitleAiNotice | null {
  const kind = NOTICE_KINDS[event.kind];
  const runId = event.runId;
  return kind && typeof runId === "string" ? { kind, runId } : null;
}
