import { zhCN } from "../../../locales/zh-CN";
import type { ViewerHostAction } from "./types";

/** What the window says after a host action; null when another window or program already shows the result. */
export function hostActionNotice(action: ViewerHostAction, answer: { accepted: boolean; route: string }): string | null {
  if (!answer.accepted) return zhCN.viewer.hostActionFailed;
  if (answer.route !== "workspace") return null;
  if (action === "saveShared") return zhCN.viewer.saveSharedQueued;
  return action === "download" ? zhCN.viewer.downloadQueued : zhCN.viewer.hostActionAccepted;
}
