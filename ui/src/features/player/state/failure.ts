import { parsePortError } from "../../../domain/portError";
import type { PlayerFailureKind } from "./types";

/** FB-12: never maps network/drive-timeout/unknown errors to `link_expired`. */
export function failureKindFromErrorCode(raw: unknown): PlayerFailureKind {
  const rawCode =
    typeof raw === "string"
      ? raw
      : parsePortError(raw, { code: "network_failed", messageKey: "player.networkFailedTitle" }).code;
  switch (rawCode) {
    case "link_expired":
      return "link_expired";
    case "quality_fallback":
      return "quality_fallback";
    case "subtitle_unavailable":
      return "subtitle_unavailable";
    case "media_unavailable":
      return "media_unavailable";
    default:
      return "network_failed";
  }
}
