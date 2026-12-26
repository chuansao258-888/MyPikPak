import { DRIVE_SPACE_MESSAGE_KEYS, driveSpaceCode, type DriveSpaceCode } from "../../../domain/driveSpace";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";

/** LC-74: why a viewer window has nothing to show; `ui/src/ipc/` sorts the error codes into these. */
export type ViewerFailureClass =
  | DriveSpaceCode
  | "session_ended"
  | "player_missing"
  | "network"
  | "timeout"
  | "unavailable"
  | "sign_in"
  | "refused"
  | "rate_limited"
  | "other";

export interface OpenFailureText {
  title: string;
  description: string;
}

const DESCRIPTIONS: Record<Exclude<ViewerFailureClass, DriveSpaceCode | "session_ended">, string> = {
  player_missing: zhCN.viewer.openFailedPlayerMissing,
  network: zhCN.viewer.openFailedNetwork,
  timeout: zhCN.viewer.openFailedTimeout,
  unavailable: zhCN.viewer.openFailedUnavailable,
  sign_in: zhCN.viewer.openFailedSignIn,
  refused: zhCN.viewer.openFailedRefused,
  rate_limited: zhCN.viewer.openFailedRateLimited,
  other: zhCN.viewer.bootstrapFailedDesc,
};

/** LC-74: what the window says when its open failed or its session ended. */
export function openFailureText(failure: ViewerFailureClass): OpenFailureText {
  if (failure === "session_ended") {
    return { title: zhCN.viewer.bootstrapClosedTitle, description: zhCN.viewer.bootstrapClosedDesc };
  }
  const quota = driveSpaceCode(failure);
  return {
    title: zhCN.viewer.bootstrapFailedTitle,
    description: quota
      ? resolveMessage(DRIVE_SPACE_MESSAGE_KEYS[quota])
      : DESCRIPTIONS[failure as keyof typeof DESCRIPTIONS],
  };
}
