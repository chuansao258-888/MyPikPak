import { useRef, type KeyboardEvent } from "react";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { useBlankClickClear } from "../../components/useBlankClickClear";
import {
  Button,
  EmptyState,
  ErrorState,
  FeedbackRegion,
  Icon,
  InlineNotice,
  LoadingState,
  PagedListFooter,
  PageHeader,
  SpaceNotice,
  type FolderPickerDialogProps,
  type IconName,
} from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { knownTotalBytes } from "../../domain/driveSpace";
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
  /** LC-58: where the archive lies, unless that is the root of the drive or unknown. */
  folder?: { id: string; name: string };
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
  folder,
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

  const { notice, setNotice, showToast, handleFailure } = useArchiveFeedback({
    sessionId,
    onPublishFeedback,
    onSessionChanged,
  });

  const {
    innerPath, entries, nextCursor, status, append, error, meta, password, selected, segments, allLoadedSelected,
    passwordOpen, passwordInput, passwordError, unlocking,
    setInnerPath, setPassword, setUnlockEpoch, setPasswordOpen, setPasswordInput, setPasswordError,
    loadMore, selectEntry, selectOnly, clearSelection, selectPaths, openWithPassword, submitPassword,
  } = useArchiveBrowser({
    port, sessionId, archiveFileId, archiveName, handleFailure, setNotice, extractOperation,
  });

  // CONS-R3 (CON-S-5): left-click on the blank area clears the selection.
  useBlankClickClear(pageRef, clearSelection);

  const {
    choosing, setChoosing, target, setTarget, confirmOpen, setConfirmOpen, busy, job, setJob, watching, setWatching,
    pollingFailed, startConfirm, confirmExtract, checkStatus, stopWatching, retryExtract, extractSummary, jobTerminal, jobReconcilable,
    spaceRefusal, setSpaceRefusal,
  } = useExtractJob({
    port, sessionId, archiveFileId, archiveName, handleFailure, setNotice, showToast, selected, selectPaths, password, meta, folder, listFolders,
    openWithPassword, extractOperation,
  });

  const navigate = (path: string | null) => {
    setInnerPath(path);
    setConfirmOpen(false);
    setSpaceRefusal(null);
    extractOperation.current = null;
    setNotice(null);
  };

  const goUp = () => {
    if (segments.length === 0) return;
    navigate(segments.slice(0, -1).join("/") || null);
  };

  const appending = append === "loading";
  const dismissNotice = () => setNotice(null);

  const backToFiles = () => {
    setJob(null);
    setTarget(null);
    setConfirmOpen(false);
    setChoosing(false);
    setPassword(null);
    onBack();
  };

  const cannotExtract = !canExtract || status !== "ready" || selected.size === 0;
  const refresh = () => {
    navigate(innerPath);
    setUnlockEpoch((value) => value + 1);
  };
  const pageMenu = usePagePanel({
    page: pageRef, menuLabel: labels.blankMenuLabel,
    commands: [
      { id: "back", icon: "chevron-left", label: labels.backToFiles, onSelect: backToFiles },
      { id: "extract", icon: "archive", label: labels.extract, disabled: cannotExtract, onSelect: startConfirm },
      refreshCommand({ label: zhCN.files.refreshLabel, disabled: status === "loading", onSelect: refresh }),
      selectAllCommand({ ids: entries.map((entry) => entry.path), selectedIds: [...selected], onChange: selectPaths,
        disabled: status !== "ready", label: (all) => (all ? labels.clearAll : labels.selectAll) }),
    ],
    onBack: segments.length > 0 ? goUp : backToFiles,
  });

  return (
    <div ref={pageRef} className="mp-archive-page mp-page" onKeyDown={(event: KeyboardEvent<HTMLDivElement>) => {
      // ESC clears (CONS-R3) unless a menu/dialog owns it.
      if (event.key === "Escape" && selected.size > 0
        && !(event.target as Element).closest?.('[role="dialog"], dialog, [role="menu"]')) {
        event.preventDefault();
        clearSelection();
      }
    }}>
      <FeedbackRegion id="archive" />
      <PageHeader title={meta.name} meta={labels.subtitle}
        controls={<div className="mp-transfers-actions" role="group" aria-label={labels.toolbarAria}>
              <Button variant="secondary" size="sm" onClick={backToFiles}>
                <Icon name="chevron-left" size={14} /><span>{labels.backToFiles}</span>
              </Button>
              <Button variant="primary" size="sm" disabled={cannotExtract}
                onClick={startConfirm}>
                <Icon name="archive" size={14} /><span>{labels.extract}</span>
              </Button>
            </div>} />

      <ArchiveLocationRow
        segments={segments}
        navigate={navigate}
        selected={selected}
        entries={entries}
        allLoadedSelected={allLoadedSelected}
        toggleAll={() => selectPaths(allLoadedSelected ? [] : entries.map((entry) => entry.path))}
        status={status}
      />

      {spaceRefusal && !confirmOpen ? (
        <SpaceNotice code={spaceRefusal} labels={zhCN.driveSpace} fullWidth
          undone={zhCN.driveSpace.undone.extract} />
      ) : null}

      {notice ? (
        <InlineNotice tone={notice.tone} message={notice.message}
          action={<Button size="sm" variant="secondary" onClick={dismissNotice}>{labels.dismiss}</Button>} />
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
          onRetryExtract={retryExtract}
          onOpenFolder={onOpenFolder}
          backToFiles={backToFiles}
        />
      ) : null}

      {confirmOpen && target ? (
        <ArchiveConfirmPanel
          selected={selected}
          target={target}
          needBytes={knownTotalBytes(entries.filter((entry) => selected.has(entry.path)).map((entry) => entry.isDirectory ? null : entry.sizeBytes))}
          spaceRefusal={spaceRefusal}
          onChangeTarget={target.id !== null && listFolders ? () => setChoosing(true) : undefined}
          setConfirmOpen={(open) => { setConfirmOpen(open); if (!open) setSpaceRefusal(null); }}
          confirmExtract={confirmExtract}
        />
      ) : null}

      {status === "loading" ? (
        <LoadingState label={labels.loadingTitle} />
      ) : status === "locked" ? (
        <EmptyState icon="archive" title={labels.passwordRequiredTitle} description={labels.passwordRequiredDesc}
          action={<Button variant="primary" onClick={openWithPassword}>{labels.enterPassword}</Button>} />
      ) : status === "error" ? (
        <ErrorState title={labels.loadErrorTitle}
          description={resolveMessage(error?.messageKey ?? "ipc.failed")}
          retryLabel={labels.retryLoad}
          onRetry={() => setUnlockEpoch((value) => value + 1)} />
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

      <PagedListFooter
        hasMore={status === "ready" && nextCursor !== null}
        append={append}
        onLoadMore={() => void loadMore()}
        onReload={() => navigate(innerPath)}
        retrying={appending}
        labels={labels}
      />
      {status === "ready" && entries.length > 0 ? <p className="mp-archive-loaded-count">{labels.loadedCount(entries.length)}</p> : null}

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
      {pageMenu}
    </div>
  );
}
