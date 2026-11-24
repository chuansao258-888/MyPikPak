import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Button,
  Checkbox,
  Dialog,
  EmptyState,
  FolderPickerDialog,
  FormField,
  Icon,
  InlineNotice,
  ProgressBar,
  Toast,
  type FolderPickerDialogProps,
  type IconName,
} from "../../components";
import { formatByteSize } from "../../domain/format";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type {
  ArchiveEntry,
  ArchiveExtractState,
  ArchivePort,
  ArchivePortError,
  ExtractStatus,
} from "./types";
import { archiveEntryName } from "./types";

const labels = zhCN.archive;

function isSafeArchivePath(path: string): boolean {
  if (path.startsWith("/") || path.includes("..") || path.includes("\\") || path.includes(":")) {
    return false;
  }
  return path.split("/").every((segment) => segment.length > 0 && segment !== ".");
}

type PageStatus = "loading" | "ready" | "error" | "locked";
type AppendStatus = "idle" | "loading" | "error" | "exhausted" | "stopped";

interface ExtractJob {
  operationId: string;
  state: ArchiveExtractState;
  completedCount: number;
  totalCount: number;
  targetFolderId: string;
  targetName: string;
  extractId: string | null;
}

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
  const [innerPath, setInnerPath] = useState<string | null>(null);
  const [entries, setEntries] = useState<ArchiveEntry[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [status, setStatus] = useState<PageStatus>("loading");
  const [append, setAppend] = useState<AppendStatus>("idle");
  const [error, setError] = useState<ArchivePortError | null>(null);
  const [meta, setMeta] = useState<{ name: string; encrypted: boolean }>({ name: archiveName, encrypted: false });
  const [password, setPassword] = useState<string | null>(null);
  const [unlockEpoch, setUnlockEpoch] = useState(0);
  const [passwordOpen, setPasswordOpen] = useState(false);
  const [passwordInput, setPasswordInput] = useState("");
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [unlocking, setUnlocking] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [choosing, setChoosing] = useState(false);
  const [target, setTarget] = useState<{ id: string; name: string } | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [job, setJob] = useState<ExtractJob | null>(null);
  const [watching, setWatching] = useState(true);
  const [pollingFailed, setPollingFailed] = useState(false);
  const [notice, setNotice] = useState<{ tone: "info" | "warning" | "error"; message: string } | null>(null);
  const [toast, setToast] = useState<{ id: number; message: string; icon: IconName } | null>(null);
  const toastSeq = useRef(0);
  const selectedTouched = useRef(false);
  const epoch = useRef(0);
  const inFlight = useRef(false);
  const seenCursors = useRef(new Set<string>());
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const extractOperation = useRef<string | null>(null);

  const showToast = (message: string, icon: IconName = "check") => {
    if (onPublishFeedback) onPublishFeedback(message, icon);
    else {
      toastSeq.current += 1;
      setToast({ id: toastSeq.current, message, icon });
    }
  };

  const handleFailure = useCallback((raw: unknown): ArchivePortError => {
    const failure = raw as ArchivePortError;
    if (failure.code === "session_changed") onSessionChangedRef.current(failure, sessionId);
    return failure;
  }, [sessionId]);

  useEffect(() => {
    const scope = ++epoch.current;
    setStatus("loading");
    setError(null);
    setEntries([]);
    setNextCursor(null);
    setAppend("idle");
    seenCursors.current = new Set();
    selectedTouched.current = false;
    port.listEntries({
      expectedSessionId: sessionId,
      archiveFileId,
      innerPath,
      password,
      cursor: null,
    }).then(
      (page) => {
        if (epoch.current !== scope) return;
        setMeta({ name: page.archiveName, encrypted: page.encrypted });
        const safe = page.entries.filter((entry) => isSafeArchivePath(entry.path));
        if (safe.length !== page.entries.length) {
          setNotice({ tone: "warning", message: labels.hostileIgnored });
        }
        setEntries(safe);
        setSelected(new Set(safe.map((entry) => entry.path)));
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
        setStatus("ready");
        setUnlocking(false);
      },
      (raw: unknown) => {
        if (epoch.current !== scope) return;
        const failure = handleFailure(raw);
        setUnlocking(false);
        if (failure.code === "archive_password_required") {
          setPasswordError(null);
          setPasswordOpen(true);
          setStatus("locked");
          return;
        }
        if (failure.code === "archive_password_incorrect") {
          setPasswordError(labels.passwordIncorrect);
          setPasswordOpen(true);
          setStatus("locked");
          return;
        }
        setError(failure);
        setStatus("error");
      },
    );
  }, [port, sessionId, archiveFileId, innerPath, password, unlockEpoch, handleFailure]);

  const loadMore = useCallback(async () => {
    if (inFlight.current || nextCursor === null) return;
    const cursor = nextCursor;
    if (seenCursors.current.has(cursor)) {
      setNextCursor(null);
      setAppend("stopped");
      return;
    }
    inFlight.current = true;
    setAppend("loading");
    const scope = epoch.current;
    try {
      const page = await port.listEntries({
        expectedSessionId: sessionId,
        archiveFileId,
        innerPath,
        password,
        cursor,
      });
      if (epoch.current !== scope) return;
      seenCursors.current.add(cursor);
      const safe = page.entries.filter((entry) => isSafeArchivePath(entry.path));
      if (safe.length !== page.entries.length) {
        setNotice((prev) => prev ?? { tone: "warning", message: labels.hostileIgnored });
      }
      setEntries((prev) => {
        const known = new Set(prev.map((entry) => entry.path));
        return [...prev, ...safe.filter((entry) => !known.has(entry.path))];
      });
      if (!selectedTouched.current) {
        setSelected((prev) => new Set([...prev, ...safe.map((entry) => entry.path)]));
      }
      if (page.nextCursor !== null && seenCursors.current.has(page.nextCursor)) {
        setNextCursor(null);
        setAppend("stopped");
      } else {
        setNextCursor(page.nextCursor);
        setAppend(page.nextCursor === null ? "exhausted" : "idle");
      }
    } catch (raw) {
      if (epoch.current !== scope) return;
      handleFailure(raw);
      setAppend("error");
    } finally {
      if (epoch.current === scope) inFlight.current = false;
    }
  }, [port, sessionId, archiveFileId, innerPath, password, nextCursor, handleFailure]);

  useEffect(() => {
    if (!job || job.state !== "extracting" || !watching) return;
    let active = true;
    const timer = window.setTimeout(() => {
      port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId }).then(
        (next: ExtractStatus) => {
          if (!active) return;
          setPollingFailed(false);
          setJob((prev) => prev && {
            ...prev,
            state: next.state,
            completedCount: next.completedCount,
            totalCount: next.totalCount,
            extractId: next.extractId ?? prev.extractId,
          });
        },
        (raw: unknown) => {
          if (!active) return;
          handleFailure(raw);
          setPollingFailed(true);
          setWatching(false);
        },
      );
    }, 600);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [job, watching, sessionId, port, handleFailure]);

  const segments = innerPath === null ? [] : innerPath.split("/").filter(Boolean);
  const allLoadedSelected = entries.length > 0 && entries.every((entry) => selected.has(entry.path));

  const toggleEntry = (path: string) => {
    selectedTouched.current = true;
    extractOperation.current = null;
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const toggleAll = () => {
    selectedTouched.current = true;
    extractOperation.current = null;
    setSelected(allLoadedSelected ? new Set() : new Set(entries.map((entry) => entry.path)));
  };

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

  const openWithPassword = () => {
    setPasswordInput("");
    setPasswordError(null);
    setPasswordOpen(true);
  };

  const submitPassword = () => {
    if (passwordInput.length === 0) return;
    setUnlocking(true);
    setPassword(passwordInput);
    setPasswordInput("");
    setPasswordOpen(false);
    setPasswordError(null);
    setUnlockEpoch((value) => value + 1);
    setNotice(null);
  };

  const startConfirm = () => {
    if (selected.size === 0) {
      setNotice({ tone: "info", message: labels.selectionEmpty });
      return;
    }
    if (meta.encrypted && password === null) {
      openWithPassword();
      return;
    }
    if (!listFolders) {
      setNotice({ tone: "warning", message: labels.targetUnavailable });
      return;
    }
    setChoosing(true);
  };

  const confirmExtract = async () => {
    if (!target || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      let operationId = extractOperation.current;
      if (!operationId) {
        operationId = await port.issueOperationId({
          expectedSessionId: sessionId,
          archiveFileId,
          targetFolderId: target.id,
          selectedPaths: [...selected],
        });
        extractOperation.current = operationId;
      }
      const started = await port.startExtract({
        expectedSessionId: sessionId,
        operationId,
        archiveFileId,
        targetFolderId: target.id,
        selectedPaths: [...selected],
        password,
      });
      setConfirmOpen(false);
      setWatching(true);
      setPollingFailed(false);
      setJob({
        operationId: started.operationId,
        state: started.state,
        completedCount: 0,
        totalCount: selected.size,
        targetFolderId: target.id,
        targetName: target.name,
        extractId: started.extractId,
      });
      if (started.state === "outcome_unknown") {
        setNotice({ tone: "warning", message: labels.unknownBody });
      }
    } catch (raw) {
      const failure = handleFailure(raw);
      if (failure.code === "outcome_unknown" || failure.retry === "reconcile") {
        if (extractOperation.current) {
          setConfirmOpen(false);
          setJob({
            operationId: extractOperation.current,
            state: "outcome_unknown",
            completedCount: 0,
            totalCount: selected.size,
            targetFolderId: target.id,
            targetName: target.name,
            extractId: null,
          });
        }
      }
      setNotice({ tone: "error", message: resolveMessage(failure.messageKey) });
    } finally {
      setBusy(false);
    }
  };

  const checkStatus = async () => {
    if (!job || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const next = await port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId });
      setPollingFailed(false);
      setJob((prev) => prev && {
        ...prev,
        state: next.state,
        completedCount: next.completedCount,
        totalCount: next.totalCount,
        extractId: next.extractId ?? prev.extractId,
      });
      if (next.state === "extracting") {
        setWatching(true);
      }
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    } finally {
      setBusy(false);
    }
  };

  const stopWatching = () => {
    setWatching(false);
    showToast(labels.watchingStoppedNotice, "pause");
  };

  const backToFiles = () => {
    setJob(null);
    setTarget(null);
    setConfirmOpen(false);
    setChoosing(false);
    setPassword(null);
    onBack();
  };

  const pickerLabels = {
    title: labels.chooseTarget,
    rootLabel: zhCN.cloud.root,
    backLabel: zhCN.files.pickerBackLabel,
    currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
    loadingLabel: zhCN.files.pickerLoadingLabel,
    emptyLabel: zhCN.files.pickerEmptyLabel,
    retryLabel: zhCN.files.pickerRetryLabel,
    reloadLabel: zhCN.files.pickerReloadLabel,
    confirmLabel: labels.useTarget,
    cancelLabel: labels.cancel,
  };

  const extractSummary = useMemo(() => {
    if (!job) return null;
    if (job.state === "extracting") {
      return {
        icon: "clock" as const,
        title: labels.processingTitle,
        body: job.totalCount > 0 ? labels.progressText(job.completedCount, job.totalCount) : labels.processingHint,
      };
    }
    if (job.state === "completed") {
      return { icon: "check" as const, title: labels.completedTitle, body: labels.completedBody };
    }
    if (job.state === "failed_wrong_password") {
      return { icon: "alert" as const, title: labels.failedWrongPasswordTitle, body: labels.failedWrongPasswordBody };
    }
    if (job.state === "failed_corrupted") {
      return { icon: "alert" as const, title: labels.failedCorruptedTitle, body: labels.failedCorruptedBody };
    }
    return { icon: "alert" as const, title: labels.unknownTitle, body: labels.unknownBody };
  }, [job]);

  const jobTerminal = job !== null && job.state !== "extracting";

  return (
    <div className="mp-archive-page">
      <div className="mp-content-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>{meta.name}</h1>
            <div className="mp-transfers-actions" role="group" aria-label={labels.toolbarAria}>
              <Button variant="secondary" size="sm" onClick={backToFiles}>
                <Icon name="chevron-left" size={14} /><span>{labels.backToFiles}</span>
              </Button>
              <Button variant="primary" size="sm" disabled={!canExtract || status !== "ready" || selected.size === 0}
                onClick={startConfirm}>
                <Icon name="archive" size={14} /><span>{labels.extract}</span>
              </Button>
            </div>
          </div>
        </div>
        <div className="mp-breadcrumb-row">{labels.subtitle}</div>
      </div>

      <div className="mp-archive-location-row">
        <nav className="mp-archive-breadcrumb" aria-label={labels.breadcrumbAria} tabIndex={0}
          onKeyDown={(event) => {
            if (event.key === "Backspace") {
              event.preventDefault();
              goUp();
            }
          }}>
          <button type="button" className="mp-archive-crumb mp-press"
            onClick={() => navigate(null)}>{labels.rootCrumb}</button>
          {segments.map((segment, index) => {
            const path = segments.slice(0, index + 1).join("/");
            return (
              <span key={path} className="mp-archive-crumb-group">
                <Icon name="chevron-right" size={12} />
                <button type="button" className="mp-archive-crumb mp-press"
                  onClick={() => navigate(path)}>{segment}</button>
              </span>
            );
          })}
        </nav>
        <div className="mp-archive-selection-tools">
          <span aria-live="polite">{labels.selectionCount(selected.size)}</span>
          <Button variant="secondary" size="sm" disabled={status !== "ready" || entries.length === 0}
            onClick={toggleAll}>{allLoadedSelected ? labels.clearAll : labels.selectAll}</Button>
        </div>
      </div>

      {notice ? (
        <InlineNotice tone={notice.tone} message={notice.message}
          action={<Button variant="secondary" size="sm" onClick={() => setNotice(null)}>{labels.dismiss}</Button>} />
      ) : null}

      {job ? (
        <section className="mp-archive-extract mp-glass-panel" aria-label={labels.extractPanelTitle}>
          <div className={`mp-archive-extract-icon mp-archive-extract-icon--${job.state}`}>
            <Icon name={extractSummary?.icon ?? "clock"} size={20} />
          </div>
          <div className="mp-archive-extract-body">
            <strong>{extractSummary?.title}</strong>
            <small>{extractSummary?.body}</small>
            {job.state === "extracting" && job.totalCount > 0 ? (
              <ProgressBar value={job.completedCount / job.totalCount} label={labels.extractPanelTitle} />
            ) : job.state === "extracting" ? (
              <ProgressBar value={null} label={labels.extractPanelTitle} />
            ) : null}
            {pollingFailed ? <small className="mp-archive-extract-error">{labels.statusFailed}</small> : null}
          </div>
          <div className="mp-archive-extract-actions">
            {job.state === "extracting" && watching ? (
              <Button variant="secondary" size="sm" onClick={stopWatching}>{labels.stopWatching}</Button>
            ) : null}
            {job.state === "extracting" && !watching && !pollingFailed ? (
              <Button variant="secondary" size="sm" onClick={() => setWatching(true)}>{labels.resumeWatching}</Button>
            ) : null}
            {job.state !== "extracting" || !watching ? (
              <Button variant="secondary" size="sm" disabled={busy} onClick={() => void checkStatus()}>
                {labels.reconcile}
              </Button>
            ) : null}
            {job.state === "completed" ? (
              <Button variant="primary" size="sm" onClick={() => onOpenFolder(job.targetFolderId)}>
                {labels.viewResult}
              </Button>
            ) : null}
            {jobTerminal ? (
              <Button variant="secondary" size="sm" onClick={backToFiles}>{labels.backToFiles}</Button>
            ) : null}
          </div>
        </section>
      ) : null}

      {confirmOpen && target ? (
        <section className="mp-archive-confirm mp-glass-panel" aria-label={labels.confirmTitle}>
          <div className="mp-archive-confirm-copy">
            <strong>{labels.confirmTitle}</strong>
            <span>{labels.confirmSelection(selected.size)}</span>
            <small>{labels.confirmTarget(target.name)}</small>
          </div>
          <div className="mp-archive-confirm-actions">
            <Button variant="secondary" disabled={busy} onClick={() => setConfirmOpen(false)}>{labels.cancel}</Button>
            <Button variant="primary" disabled={busy} onClick={() => void confirmExtract()}>{labels.confirmExtract}</Button>
          </div>
        </section>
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
        <div className="mp-archive-entries mp-glass-panel" role="list" aria-label={labels.listAria}>
          {entries.map((entry) => {
            const name = archiveEntryName(entry.path);
            const checked = selected.has(entry.path);
            return (
              <div key={entry.path} role="listitem" className="mp-archive-entry"
                data-directory={entry.isDirectory ? "true" : "false"}
                onDoubleClick={() => {
                  if (entry.isDirectory) navigate(entry.path);
                }}>
                <Checkbox
                  checked={checked}
                  label={checked ? labels.unselectItem(name) : labels.selectItem(name)}
                  onChange={() => toggleEntry(entry.path)}
                />
                <span className={`mp-task-tile mp-tile-${entry.isDirectory ? "folder" : "doc"}`} aria-hidden="true">
                  <Icon name={entry.isDirectory ? "folder" : "doc"} size={16} />
                </span>
                <button type="button" className="mp-archive-entry-name mp-press"
                  onClick={() => {
                    if (entry.isDirectory) navigate(entry.path);
                    else toggleEntry(entry.path);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && entry.isDirectory) {
                      event.preventDefault();
                      navigate(entry.path);
                    }
                  }}>
                  <span title={name}>{name}</span>
                  <small>
                    {entry.isDirectory ? labels.directory : formatByteSize(entry.sizeBytes, "file", "—")}
                  </small>
                </button>
                {entry.isDirectory ? (
                  <button type="button" className="mp-archive-open mp-press" aria-label={labels.openDir(name)}
                    onClick={() => navigate(entry.path)}>
                    <Icon name="chevron-right" size={16} />
                  </button>
                ) : <span className="mp-archive-open-spacer" aria-hidden="true" />}
              </div>
            );
          })}
        </div>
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

      <Dialog open={passwordOpen} labelledBy="archive-password-title" className="mp-archive-password"
        originElement={null} closeDisabled={unlocking} onClose={() => {
          setPasswordOpen(false);
          setPasswordInput("");
          setPasswordError(null);
        }}>
        <header className="mp-dialog-header">
          <h2 id="archive-password-title">{labels.passwordTitle}</h2>
          <button type="button" className="mp-detail-close" aria-label={labels.close}
            data-dialog-cancel><Icon name="x" size={16} /></button>
        </header>
        <div className="mp-dialog-body">
          <p>{labels.passwordHint}</p>
          <FormField label={labels.passwordLabel} type="password" value={passwordInput}
            autoFocus error={passwordError} onChange={(value) => {
              setPasswordInput(value);
              if (passwordError) setPasswordError(null);
            }} />
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" data-dialog-cancel>{labels.cancel}</Button>
          <Button variant="primary" disabled={passwordInput.length === 0 || unlocking}
            onClick={submitPassword}>{labels.passwordSubmit}</Button>
        </footer>
      </Dialog>

      {choosing && listFolders ? (
        <FolderPickerDialog open mode="copy" sourceIds={[]} allowRoot={false} sessionId={sessionId}
          labels={pickerLabels} listFolders={listFolders}
          originElement={null}
          onClose={() => setChoosing(false)}
          onConfirm={(picked) => {
            setChoosing(false);
            if (picked.id === null) {
              setNotice({ tone: "warning", message: labels.targetUnavailable });
              return;
            }
            extractOperation.current = null;
            setTarget({ id: picked.id, name: picked.name });
            setConfirmOpen(true);
            setNotice(null);
          }} />
      ) : null}

      {!onPublishFeedback && toast ? <Toast key={toast.id} message={toast.message} icon={toast.icon} onDone={() => setToast(null)} /> : null}
    </div>
  );
}
