import { Button, InlineNotice } from "../../../components";
import { parseDrivePortError, type DrivePortError } from "../../files";
import { resolveMessage } from "../../../locales/zh-CN";
import type { SessionChanged } from "../state/types";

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
    action={receipt && onReconcile ? <Button variant="secondary" size="sm" onClick={() => onReconcile(receipt)}>重新核对</Button>
      : error.code === "operation_not_found" && onReload ? <Button variant="secondary" size="sm" onClick={onReload}>重新读取</Button> : undefined} />;
}
