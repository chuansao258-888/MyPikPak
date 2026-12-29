import { useCallback, useState } from "react";
import { useOptionalFeedback } from "../../../components";
import { newRequestId } from "../../../domain/id";
import { shares as copy } from "../../../locales/zh-CN/shares";
import type { DrivePort } from "../../files";

type Folder = { id: string | null; name: string };
type NoticeAction = { label: string; onClick: () => void };
type FailedMove = { landing: Folder | null; target: Folder; ids: string[] };

interface UseSavedNoticeOptions {
  sessionId: string;
  onOpenFolder?: (folderId: string | null, name: string) => void;
  publish?: (message: string, action: NoticeAction) => void;
  moveEntries?: DrivePort["moveEntries"];
  onContentRevision?: () => void;
}

// reuse-ignore: hook for the words and the repeated move after a save; BatchResultNotice draws the rows of a batch
export function useSavedNotice({
  sessionId,
  onOpenFolder,
  publish,
  moveEntries,
  onContentRevision,
}: UseSavedNoticeOptions) {
  const feedback = useOptionalFeedback();
  const [failed, setFailedState] = useState<FailedMove | null>(null);
  const [pending, setPending] = useState(false);

  const publishNotice = useCallback((message: string, action?: NoticeAction) => {
    if (publish) (publish as (message: string, action?: NoticeAction) => void)(message, action);
    else feedback?.publish({ kind: "success", tone: "success", message, action });
  }, [feedback, publish]);

  const openAction = useCallback((folder: Folder | null): NoticeAction | undefined => (
    folder && onOpenFolder
      ? { label: copy.external.openFolder, onClick: () => onOpenFolder(folder.id, folder.name) }
      : undefined
  ), [onOpenFolder]);

  const show = useCallback((folder: Folder | null) => {
    setFailedState(null);
    const message = folder ? copy.external.savedAt(folder.name) : copy.external.savedFeedback;
    publishNotice(message, openAction(folder));
  }, [openAction, publishNotice]);

  const showReconciled = useCallback((folder: Folder | null) => {
    setFailedState(null);
    const message = folder ? copy.external.savedAt(folder.name) : copy.external.reconciledFeedback;
    publishNotice(message, openAction(folder));
  }, [openAction, publishNotice]);

  const setFailed = useCallback((failure: FailedMove) => {
    setFailedState(failure);
  }, []);

  const retry = useCallback(async () => {
    if (!failed || !moveEntries || pending || !failed.ids.length) return;
    const attempt = failed;
    setPending(true);
    try {
      const result = await moveEntries({
        expectedSessionId: sessionId,
        requestId: newRequestId(),
        entryIds: attempt.ids,
        targetFolderId: attempt.target.id,
      });
      const moved = result.results.length === attempt.ids.length
        && attempt.ids.every((id) => result.results.filter((item) => (
          item.entryId === id && item.outcome === "succeeded"
        )).length === 1);
      if (moved) {
        onContentRevision?.();
        show(attempt.target);
      }
    } catch {
      // Keep the warning available for another attempt.
    } finally {
      setPending(false);
    }
  }, [failed, moveEntries, onContentRevision, pending, sessionId, show]);

  const warning = failed
    ? copy.external.moveFailed(failed.landing?.name ?? copy.external.savedFeedback, failed.target.name)
    : null;

  return { failed, warning, pending, setFailed, retry, show, showReconciled };
}
