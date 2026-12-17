import { Button, InlineNotice } from "../../../components";
import { parseDrivePortError, type DrivePortError } from "../../files";
import { resolveMessage } from "../../../locales/zh-CN";
import { shares } from "../../../locales/zh-CN/shares";
import type { SessionChanged } from "../state/types";

const OPERATION_NOT_FOUND = "operation_not_found";

export function shareError(error: unknown, sessionId: string, onSessionChanged?: SessionChanged): DrivePortError {
  const parsed = parseDrivePortError(error);
  if (parsed.code === "session_changed") onSessionChanged?.(parsed, sessionId);
  return parsed;
}

export function ShareFeedback({ error, onReconcile, onReload }: {
  error: DrivePortError | null;
  onReconcile?: (receipt: string) => void;
  onReload?: () => void;
}) {
  if (!error) return null;
  const receipt = error.retry === "reconcile" && error.operationId;
  return <InlineNotice tone={receipt ? "warning" : "error"} message={resolveMessage(error.messageKey)}
    action={receipt && onReconcile ? <Button variant="secondary" size="sm" onClick={() => onReconcile(receipt)}>{shares.recheck}</Button>
      : error.code === OPERATION_NOT_FOUND && onReload ? <Button variant="secondary" size="sm" onClick={onReload}>{shares.reload}</Button> : undefined} />;
}
