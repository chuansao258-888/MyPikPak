import { useRef, type KeyboardEvent } from "react";
import { handleListShortcut } from "../../components/listShortcuts";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import {
  Button,
  EmptyState,
  Icon,
  InlineNotice,
  PageHeader,
  Toast,
  type FolderPickerDialogProps,
  type IconName,
} from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { ArchiveConfirmPanel } from "./components/ArchiveConfirmPanel";
import { ArchiveEntriesList } from "./components/ArchiveEntriesList";
import { ArchiveExtractPanel } from "./components/ArchiveExtractPanel";
import { ArchiveLocationRow } from "./components/ArchiveLocationRow";
import { ArchivePasswordDialog } from "./dialogs/ArchivePasswordDialog";
import { ArchiveTargetPickerDialog } from "./dialogs/ArchiveTargetPickerDialog";
import { useArchiveBrowser } from "./hooks/useArchiveBrowser";
import { useArchiveFeedback } from "./hooks/useArchiveFeedback";
import { useExtractJob } from "./hooks/useExtractJob";
import type { ArchivePort, ArchivePortError } from "./state/types";

const labels = zhCN.archive;

export interface ArchivePreviewPageProps {
  sessionId: string;
  archiveFileId: string;
  archiveName: string;
  port: ArchivePort;
  canExtract: boolean;
  listFolders?: FolderPickerDialogProps["listFolders"];
  onBack: () => void;
  onOpenFolder: (folderId: string) => void;
  onSessionChanged: (error: ArchivePortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
}

export function ArchivePreviewPage({
  sessionId,
  archiveFileId,
  archiveName,
  port,
  canExtract,
  listFolders,
  onBack,
  onOpenFolder,
  onSessionChanged,
  onPublishFeedback,
}: ArchivePreviewPageProps) {
  const extractOperation = useRef<string | null>(null);
  const pageRef = useRef<HTMLDivElement>(null);

  const { notice, setNotice, toast, setToast, showToast, handleFailure } = useArchiveFeedback({
    sessionId,
    onPublishFeedback,
    onSessionChanged,
  });

  const {
    innerPath, entries, nextCursor, status, append, error, meta, password, selected, segments, allLoadedSelected,
    passwordOpen, passwordInput, passwordError, unlocking,
    setInnerPath, setPassword, setUnlockEpoch, setPasswordOpen, setPasswordInput, setPasswordError,
    loadMore, selectEntry, selectOnly, clearSelection, toggleAll, openWithPassword, submitPassword,
  } = useArchiveBrowser({
    port, sessionId, archiveFileId, archiveName, handleFailure, setNotice, extractOperation,
  });

  // CONS-R3 (CON-S-5): left-click on the blank area clears the selection.
  useBlankClickClear(pageRef, clearSelection);

  const {
    choosing, setChoosing, target, setTarget, confirmOpen, setConfirmOpen, busy, job, setJob, watching, setWatching,
    pollingFailed, startConfirm, confirmExtract, checkStatus, stopWatching, extractSummary, jobTerminal, jobReconcilable,
  } = useExtractJob({
    port, sessionId, archiveFileId, handleFailure, setNotice, showToast, selected, password, meta, listFolders,
    openWithPassword, extractOperation,
  });

  const navigate = (path: string | null) => {
    setInnerPath(path);
    setConfirmOpen(false);
    extractOperation.current = null;
    setNotice(null);
  };

  const goUp = () => {
    if (segments.length === 0) return;
    navigate(segments.slice(0, -1).join("/") || null);
  };

  const backToFiles = () => {
    setJob(null);
    setTarget(null);
    setConfirmOpen(false);
    setChoosing(false);
    setPassword(null);
    onBack();
  };

  return (
    <div ref={pageRef} className="mp-archive-page mp-page" onKeyDown={(event: KeyboardEvent<HTMLDivElement>) => {
      // CONS-R5: Ctrl+A runs the same function as the 全选 button; Delete/F2 do not
      // exist on this page (archive: none). ESC clears (CONS-R3) unless a menu/dialog owns it.
      if (handleListShortcut(event, { onSelectAll: toggleAll })) return;
      if (event.key === "Escape" && selected.size > 0
        && !(event.target as Element).closest?.('[role="dialog"], dialog, [role="menu"]')) {
        event.preventDefault();
        clearSelection();
      }
    }}>
      <PageHeader title={meta.name} meta={labels.subtitle}
        controls={<div className="mp-transfers-actions" role="group" aria-label={labels.toolbarAria}>
              <Button variant="secondary" size="sm" onClick={backToFiles}>
                <Icon name="chevron-left" size={14} /><span>{labels.backToFiles}</span>
              </Button>
              <Button variant="primary" size="sm" disabled={!canExtract || status !== "ready" || selected.size === 0}
                onClick={startConfirm}>
                <Icon name="archive" size={14} /><span>{labels.extract}</span>
              </Button>
            </div>} />

      <ArchiveLocationRow
        segments={segments}
        navigate={navigate}
        goUp={goUp}
        selected={selected}
        entries={entries}
        allLoadedSelected={allLoadedSelected}
        toggleAll={toggleAll}
        status={status}
      />

      {notice ? (
        <InlineNotice tone={notice.tone} message={notice.message}
          action={<Button variant="secondary" size="sm" onClick={() => setNotice(null)}>{labels.dismiss}</Button>} />
      ) : null}

      {job ? (
        <ArchiveExtractPanel
          job={job}
          extractSummary={extractSummary}
          pollingFailed={pollingFailed}
          watching={watching}
          busy={busy}
          jobTerminal={jobTerminal}
          jobReconcilable={jobReconcilable}
          stopWatching={stopWatching}
          checkStatus={checkStatus}
          setWatching={setWatching}
          onOpenFolder={onOpenFolder}
          backToFiles={backToFiles}
        />
      ) : null}

      {confirmOpen && target ? (
        <ArchiveConfirmPanel
          selected={selected}
          target={target}
          busy={busy}
          setConfirmOpen={setConfirmOpen}
          confirmExtract={confirmExtract}
        />
      ) : null}

      {status === "loading" ? (
        <EmptyState icon="clock" title={labels.loadingTitle} description={labels.loadingDesc} />
      ) : status === "locked" ? (
        <EmptyState icon="archive" title={labels.passwordRequiredTitle} description={labels.passwordRequiredDesc}
          action={<Button variant="primary" onClick={openWithPassword}>{labels.enterPassword}</Button>} />
      ) : status === "error" ? (
        <EmptyState icon="alert" title={labels.loadErrorTitle}
          description={resolveMessage(error?.messageKey ?? "ipc.failed")}
          action={
            <div className="mp-archive-error-actions">
              {error?.code === "archive_password_required" || error?.code === "archive_password_incorrect" ? (
                <Button variant="primary" onClick={openWithPassword}>{labels.enterPassword}</Button>
              ) : (
                <Button variant="primary" onClick={() => setUnlockEpoch((value) => value + 1)}>
                  <Icon name="retry" size={16} /><span>{labels.retryLoad}</span>
                </Button>
              )}
            </div>
          } />
      ) : entries.length === 0 ? (
        <EmptyState icon="folder-open" title={labels.emptyTitle} description={labels.emptyDesc}
          action={segments.length > 0 ? <Button variant="secondary" onClick={goUp}>{labels.upOneLevel}</Button> : undefined} />
      ) : (
        <ArchiveEntriesList
          entries={entries}
          selected={selected}
          navigate={navigate}
          selectEntry={selectEntry}
          selectOnly={selectOnly}
          canExtract={canExtract && status === "ready"}
          onExtractSelected={startConfirm}
        />
      )}

      {status === "ready" && nextCursor !== null ? (
        <div className="mp-archive-load-more">
          <Button variant="secondary" size="sm" disabled={append === "loading"}
            onClick={() => void loadMore()}>
            {append === "loading" ? labels.loadingMore : labels.loadMore}
          </Button>
        </div>
      ) : null}
      {append === "error" ? (
        <InlineNotice tone="warning" message={labels.appendError}
          action={<Button variant="secondary" size="sm" onClick={() => void loadMore()}>{labels.appendRetry}</Button>} />
      ) : null}
      {append === "stopped" ? (
        <InlineNotice tone="warning" message={labels.appendStopped}
          action={<Button variant="secondary" size="sm" onClick={() => navigate(innerPath)}>{labels.reload}</Button>} />
      ) : null}
      {status === "ready" ? <p className="mp-archive-loaded-count">{labels.loadedCount(entries.length)}</p> : null}

      <ArchivePasswordDialog
        passwordOpen={passwordOpen}
        unlocking={unlocking}
        passwordInput={passwordInput}
        passwordError={passwordError}
        setPasswordOpen={setPasswordOpen}
        setPasswordInput={setPasswordInput}
        setPasswordError={setPasswordError}
        submitPassword={submitPassword}
      />

      <ArchiveTargetPickerDialog
        choosing={choosing}
        listFolders={listFolders}
        sessionId={sessionId}
        setChoosing={setChoosing}
        setTarget={setTarget}
        setConfirmOpen={setConfirmOpen}
        setNotice={setNotice}
        extractOperation={extractOperation}
      />

      {!onPublishFeedback && toast ? <Toast key={toast.id} message={toast.message} icon={toast.icon} onDone={() => setToast(null)} /> : null}
    </div>
  );
}
