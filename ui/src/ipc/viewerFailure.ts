import { driveSpaceCode } from "../domain/driveSpace";
import type { ViewerFailureClass } from "../features/viewer";

/** LC-74: the error code of a failed open or an ended session, as the class the viewer has a text for. */
export function classifyViewerFailure(code: string): ViewerFailureClass {
  const quota = driveSpaceCode(code);
  if (quota) return quota;
  switch (code) {
    case "session_changed":
    case "stale_session":
      return "session_ended";
    // The host answers this when libmpv is missing, changed or cannot start.
    case "unsupported_capability":
      return "player_missing";
    case "network_failed":
    case "drive_timeout":
      return "network";
    case "playback_open_timeout":
      return "timeout";
    case "media_unavailable":
    case "drive_not_found":
      return "unavailable";
    case "auth_expired":
      return "sign_in";
    case "permission_denied":
    case "auth_denied":
      return "refused";
    case "rate_limited":
      return "rate_limited";
    default:
      return "other";
  }
}
