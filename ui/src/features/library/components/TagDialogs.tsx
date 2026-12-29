import { useEffect, useRef, useState } from "react";
import { ActionButton, Button, Dialog, Input } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { InlineNotice } from "../../../components/InlineNotice";
import { foldLibraryName, type LibraryEntity, type LibraryPort, type LibraryTagMerge } from "../../../domain/library";
import { isOutcomeUnknownError, isTimeoutError, parsePortError } from "../../../domain/portError";
import { useStepAsideNotice, type StepAsideNotice } from "../../../components/feedback/useStepAsideNotice";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { useBatchTagEdits, type BatchTagWork } from "../hooks/useBatchTagEdits";

export type { BatchTagWork };

const text = zhCN.library.metadata;

export interface TagRenameSubmission {
  tag: LibraryEntity;
  name: string;
  confirmMerge: boolean;
  sessionId: string;
}

export interface TagDeleteSubmission {
  tag: LibraryEntity;
  sessionId: string;
}

export async function runTagRename({
  port,
  submission,
  notices,
  isCurrentSession,
  onOptimisticRename,
  onRollbackRename,
  onSaved,
  onViewFailure,
  onMergeRequired,
}: {
  port: Pick<LibraryPort, "tagRename">;
  submission: TagRenameSubmission;
  notices: StepAsideNotice;
  isCurrentSession: (expectedSessionId: string) => boolean;
  onOptimisticRename?: (entityId: number, name: string) => void;
  onRollbackRename?: (entityId: number, attemptedName: string, oldName: string) => void;
  onSaved: (affected: number, savedName: string, entityId: number) => void;
  onViewFailure?: (tag: LibraryEntity, typedName: string, errorMessage: string) => void;
  onMergeRequired?: (tag: LibraryEntity, typedName: string, merge: LibraryTagMerge) => void;
}): Promise<void> {
  onOptimisticRename?.(submission.tag.entityId, submission.name);
  try {
    const result = await port.tagRename({
      expectedSessionId: submission.sessionId,
      entityId: submission.tag.entityId,
      name: submission.name,
      confirmMerge: submission.confirmMerge,
    });
    if (!isCurrentSession(submission.sessionId)) return;
    if (result.mergeRequired) {
      onRollbackRename?.(submission.tag.entityId, submission.name, submission.tag.name);
      const merge = result.mergeRequired;
      let noticeId: number | undefined;
      noticeId = notices.attention({
        replaceKey: `tag-rename-merge:${submission.tag.entityId}`,
        message: text.mergePendingNamedNotice(merge.targetName),
        kind: "partial",
        tone: "warning",
        action: onMergeRequired ? {
          label: zhCN.shell.app.view,
          onClick: () => {
            notices.dismiss(noticeId);
            onMergeRequired(submission.tag, submission.name, merge);
          },
        } : undefined,
      });
      return;
    }
    onSaved(result.affectedWorks, submission.name, submission.tag.entityId);
  } catch (raw) {
    if (!isCurrentSession(submission.sessionId)) return;
    onRollbackRename?.(submission.tag.entityId, submission.name, submission.tag.name);
    const parsed = parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
    const reason = resolveMessage(parsed.messageKey, text.saveFailed);
    const unknown = isOutcomeUnknownError(parsed) || isTimeoutError(parsed);
    let noticeId: number | undefined;
    noticeId = notices.attention({
      replaceKey: `tag-rename:${submission.tag.entityId}`,
      message: unknown
        ? text.renameUnknownNotice(submission.tag.name, reason)
        : text.renameFailedNotice(submission.tag.name, reason),
      kind: unknown ? "partial" : "error",
      tone: unknown ? "warning" : "error",
      action: onViewFailure ? {
        label: zhCN.shell.app.view,
        onClick: () => {
          notices.dismiss(noticeId);
          onViewFailure(submission.tag, submission.name, reason);
        },
      } : undefined,
    });
  }
}

export async function runTagDelete({
  port,
  submission,
  notices,
  isCurrentSession,
  onOptimisticDelete,
  onRollbackDelete,
  onSaved,
  onViewFailure,
}: {
  port: Pick<LibraryPort, "tagDelete">;
  submission: TagDeleteSubmission;
  notices: StepAsideNotice;
  isCurrentSession: (expectedSessionId: string) => boolean;
  onOptimisticDelete?: (entityId: number) => void;
  onRollbackDelete?: (tag: LibraryEntity) => void;
  onSaved: (affected: number) => void;
  onViewFailure?: (tag: LibraryEntity, errorMessage: string) => void;
}): Promise<void> {
  onOptimisticDelete?.(submission.tag.entityId);
  try {
    const result = await port.tagDelete({
      expectedSessionId: submission.sessionId,
      entityId: submission.tag.entityId,
    });
    if (!isCurrentSession(submission.sessionId)) return;
    onSaved(result.affectedWorks);
  } catch (raw) {
    if (!isCurrentSession(submission.sessionId)) return;
    onRollbackDelete?.(submission.tag);
    const parsed = parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
    const reason = resolveMessage(parsed.messageKey, text.removeFailed);
    const unknown = isOutcomeUnknownError(parsed) || isTimeoutError(parsed);
    let noticeId: number | undefined;
    noticeId = notices.attention({
      replaceKey: `tag-delete:${submission.tag.entityId}`,
      message: unknown
        ? text.deleteUnknownNotice(submission.tag.name, reason)
        : text.deleteFailedNotice(submission.tag.name, reason),
      kind: unknown ? "partial" : "error",
      tone: unknown ? "warning" : "error",
      action: onViewFailure ? {
        label: zhCN.shell.app.view,
        onClick: () => {
          notices.dismiss(noticeId);
          onViewFailure(submission.tag, reason);
        },
      } : undefined,
    });
  }
}

export function TagRenameDialog({
  open,
  tag,
  port,
  sessionId,
  originElement,
  knownTags,
  initialName,
  initialError = "",
  initialMerge = null,
  onClose,
  onSaved,
  onSubmit,
}: {
  open: boolean;
  tag: LibraryEntity | null;
  port: Pick<LibraryPort, "tagRename">;
  sessionId: string;
  originElement: HTMLElement | null;
  knownTags?: ReadonlyArray<{ entityId: number; name: string; count?: number }>;
  initialName?: string;
  initialError?: string;
  initialMerge?: LibraryTagMerge | null;
  onClose: () => void;
  onSaved: (affected: number) => void;
  onSubmit?: (submission: TagRenameSubmission) => void;
}) {
  const [name, setName] = useState("");
  const [merge, setMerge] = useState<LibraryTagMerge | null>(null);
  const [error, setError] = useState("");
  const submittedRef = useRef(false);
  const notices = useStepAsideNotice({ sessionId });

  useEffect(() => {
    if (open && tag) {
      setName(initialName !== undefined ? initialName : tag.name);
      setMerge(initialMerge);
      setError(initialError);
      submittedRef.current = false;
    }
  }, [open, tag, initialName, initialError, initialMerge]);

  const submit = (confirmMerge: boolean) => {
    if (!tag || submittedRef.current) return;
    const trimmed = name.trim() || tag.name;
    // When the page already shows another tag with the same name, ask before closing.
    if (!confirmMerge && !merge && knownTags) {
      const folded = foldLibraryName(trimmed);
      const conflict = knownTags.find(
        (other) => other.entityId !== tag.entityId && foldLibraryName(other.name) === folded,
      );
      if (conflict) {
        setMerge({
          targetEntityId: conflict.entityId,
          targetName: conflict.name,
          targetWorkCount: conflict.count ?? 0,
        });
        return;
      }
    }
    submittedRef.current = true;
    const submission: TagRenameSubmission = {
      tag,
      name: trimmed,
      confirmMerge,
      sessionId,
    };
    onClose();
    if (onSubmit) {
      onSubmit(submission);
      return;
    }
    void runTagRename({
      port,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onSaved: (affected) => onSaved(affected),
    });
  };

  return <Dialog open={open} closeLabel={zhCN.common.close} title={text.renameTitle} originElement={originElement} onClose={onClose}
    footer={<>
      <Button variant="secondary" onClick={onClose}>{zhCN.library.scrape.cancel}</Button>
      <Button data-dialog-confirm variant="primary" disabled={!name.trim()}
        onClick={() => submit(Boolean(merge))}>{merge ? text.mergeConfirm : text.renameTitle}</Button>
    </>}>
    <div className="mp-dialog-body mp-lib-tag-dialog">
      {merge ? <p>{text.mergeBody(tag?.name ?? "", merge.targetName, merge.targetWorkCount)}</p> : <>
        <label htmlFor="mp-lib-tag-name">{text.renameLabel}</label>
        <Input id="mp-lib-tag-name" value={name} autoFocus onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing && name.trim()) {
              event.preventDefault();
              submit(false);
            }
          }} />
      </>}
      {error && <InlineNotice tone="error" message={error} />}
    </div>
  </Dialog>;
}

export function TagDeleteDialog({
  open,
  tag,
  port,
  sessionId,
  originElement,
  initialError = "",
  onClose,
  onSaved,
  onSubmit,
}: {
  open: boolean;
  tag: LibraryEntity | null;
  port: Pick<LibraryPort, "tagDelete">;
  sessionId: string;
  originElement: HTMLElement | null;
  initialError?: string;
  onClose: () => void;
  onSaved: (affected: number) => void;
  onSubmit?: (submission: TagDeleteSubmission) => void;
}) {
  const [error, setError] = useState("");
  const submittedRef = useRef(false);
  const notices = useStepAsideNotice({ sessionId });

  useEffect(() => {
    if (open) {
      setError(initialError);
      submittedRef.current = false;
    }
  }, [open, initialError]);

  const remove = () => {
    if (!tag || submittedRef.current) return;
    submittedRef.current = true;
    const submission: TagDeleteSubmission = { tag, sessionId };
    onClose();
    if (onSubmit) {
      onSubmit(submission);
      return;
    }
    void runTagDelete({
      port,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onSaved,
    });
  };

  return <ConfirmDialog open={open} tier="destructive" title={text.deleteTitle}
    body={<div className="mp-lib-tag-dialog">
      <p>{tag ? text.deleteBody(tag.name, tag.count) : ""}</p>
      {error && <InlineNotice tone="error" message={error} />}
    </div>}
    confirmLabel={text.deleteConfirm} cancelLabel={zhCN.library.scrape.cancel}
    originElement={originElement} onClose={onClose} onConfirm={remove} />;
}

export function BatchTagDialog({ open, works, port, sessionId, tagOptions, originElement, onClose, onSaved }: {
  open: boolean;
  works: BatchTagWork[];
  port: Pick<LibraryPort, "workDetails" | "tagsEdit">;
  sessionId: string;
  tagOptions: Array<{ entityId: number; name: string }>;
  originElement: HTMLElement | null;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [value, setValue] = useState("");
  const notices = useStepAsideNotice({ sessionId });
  const edits = useBatchTagEdits({ open, works, port, sessionId, tagOptions, notices, onSaved });

  const add = () => {
    const name = value.trim();
    if (!name) return;
    setValue("");
    edits.add(name);
  };

  return <Dialog open={open} closeLabel={zhCN.common.close} title={text.batchTitle} originElement={originElement} onClose={onClose}
    footer={<Button variant="secondary" onClick={onClose}>{zhCN.library.scrape.close}</Button>}>
    <div className="mp-dialog-body mp-lib-tag-dialog mp-lib-batch-tags">
      <p>{text.batchHint(works.length)}</p>
      <div className="mp-lib-batch-add">
        <Input value={value} aria-label={text.placeholder} placeholder={text.placeholder}
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); add(); } }} />
        <Button data-dialog-confirm variant="secondary" disabled={!value.trim()} onClick={add}>{text.batchAdd}</Button>
      </div>
      <ul role="list">
        {[...edits.coverage.entries()].sort((a, b) => b[1].folders.size - a[1].folders.size || a[1].name.localeCompare(b[1].name)).map(([entityId, entry]) => (
          <li key={entityId}>
            <span className="mp-text-truncate" title={entry.name}>{entry.name}</span>
            <span className="mp-lib-batch-coverage">{entry.folders.size >= works.length ? text.coverageAll : text.coverage(entry.folders.size, works.length)}</span>
            <ActionButton intent="link" aria-label={text.batchRemove(entry.name)}
              onClick={() => edits.remove(entityId)}>×</ActionButton>
          </li>
        ))}
      </ul>
      {edits.error && <InlineNotice tone="error" message={edits.error} />}
    </div>
  </Dialog>;
}
