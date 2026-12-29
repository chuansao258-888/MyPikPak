import { useEffect, useRef, useState } from "react";
import { Button, Dialog, FolderPickerDialog, Icon, IconButton, InlineNotice, SpaceNotice, SpaceShortfallHint, Textarea } from "../../../components";
import { useAutoGrowTextarea } from "../../../components/useAutoGrowTextarea";
import { Truncate } from "../../../components/Truncate";
import type { PickerFolder } from "../../../components";
import { newRequestId } from "../../../domain/id";
import { driveSpaceCode, knownTotalBytes, type DriveSpaceCode } from "../../../domain/driveSpace";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type {
  ClipboardMagnet,
  CloudAdmissionItem,
  CloudCreateLineInput,
  CloudPort,
  CloudPortError,
  CloudTarget,
  LineCheck,
  LineStatus,
} from "../state/types";
import { isSubmittableLine } from "../state/types";

const labels = zhCN.cloud;

type GrantKind = "torrent" | "magnet" | "url";

interface GrantRow {
  grantId: string;
  kind: GrantKind;
  displayName: string;
}

interface RowView {
  key: string;
  index: number;
  title: string;
  hint: string;
  status: LineStatus;
  kind: "url" | "magnet" | "torrent";
  text?: string;
  grantId?: string;
  onRemove?: () => void;
}

interface UnknownResult {
  item: CloudAdmissionItem;
  title: string;
}

export interface CloudCreateSubmitLine {
  index: number;
  kind: "magnet" | "url" | "torrent";
  grantId?: string;
  text?: string;
  displayName: string;
}

export interface CloudCreateInitialState {
  lines: CloudCreateSubmitLine[];
  items: CloudAdmissionItem[];
}

export interface CloudCreateDialogProps {
  sessionId: string;
  port: CloudPort;
  target: CloudTarget;
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  canReconcile: boolean;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  /**
   * CLIP-2c / MAG-1c: magnet links handed over from outside the dialog
   * (clipboard bar 「添加」, `magnet:` protocol). They arrive as ready grants,
   * are appended to the list and never submitted on their own.
   */
  externalGrants?: CloudPrefillGrant[];
  /** LC-124 R1/R4: hands the links to `useRunningSaves` and closes in the same frame. */
  onSubmitLinks?: (input: { target: CloudTarget; lines: CloudCreateSubmitLine[] }) => void;
  /** LC-124 R3/R4: restores failed/unknown lines and their reasons from a saved record. */
  initialState?: CloudCreateInitialState;
  /** LC-124 R8: reconcile an unknown line without resubmitting. */
  onReconcileItem?: (operationId: string) => void;
  onClose: () => void;
  onCreated: (items: CloudAdmissionItem[]) => void;
  /** LC-59: gets the tasks that were just added; without an id the state of one is not known. */
  onOpenTasks: (taskIds: (string | null)[], filter?: "active") => void;
  onTargetChange: (target: CloudTarget) => void;
  onSessionChanged: (error: CloudPortError, expectedSessionId: string) => void;
}

/** A one-shot magnet grant waiting to be shown in the dialog. */
export interface CloudPrefillGrant {
  grantId: string;
  displayName: string;
  kind?: "magnet" | "url";
}

export function CloudCreateDialog({
  sessionId,
  port,
  target,
  listFolders,
  canReconcile,
  originElement,
  externalGrants,
  onSubmitLinks,
  initialState,
  onReconcileItem,
  onClose,
  onCreated,
  onOpenTasks,
  onTargetChange,
  onSessionChanged,
}: CloudCreateDialogProps) {
  const [text, setText] = useState(() => {
    if (!initialState) return "";
    const settled = new Set(
      initialState.items
        .filter((item) => item.outcome === "confirmed" || item.outcome === "outcome_unknown")
        .map((item) => item.index),
    );
    return initialState.lines
      .filter((line) => !settled.has(line.index) && !line.grantId && line.text)
      .map((line) => line.text!)
      .join("\n");
  });
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  useAutoGrowTextarea(textareaRef, text);
  const [grants, setGrants] = useState<GrantRow[]>(() => {
    const base: GrantRow[] = (externalGrants ?? []).map((grant) => ({
      grantId: grant.grantId,
      kind: grant.kind ?? "magnet",
      displayName: grant.displayName,
    }));
    if (!initialState) return base;
    const settled = new Set(
      initialState.items
        .filter((item) => item.outcome === "confirmed" || item.outcome === "outcome_unknown")
        .map((item) => item.index),
    );
    const restored = initialState.lines
      .filter((line) => !settled.has(line.index) && line.grantId)
      .map((line) => ({
        grantId: line.grantId!,
        kind: line.kind,
        displayName: line.displayName,
      }));
    return [...base, ...restored];
  });
  const [checks, setChecks] = useState<LineCheck[]>([]);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<CloudPortError | null>(null);
  const [clipboard, setClipboard] = useState<ClipboardMagnet | null>(null);
  const [clipboardNotice, setClipboardNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<CloudPortError | null>(null);
  /** SPC-B03: a refusal stopped the run; the links that were not created stay. */
  const [refusal, setRefusal] = useState<{ code: DriveSpaceCode; done: number; remaining: number } | null>(null);
  const [unknownResults, setUnknownResults] = useState<UnknownResult[]>(() => {
    if (!initialState) return [];
    const byIndex = new Map(initialState.lines.map((line) => [line.index, line.displayName]));
    return initialState.items
      .filter((item) => item.outcome !== "confirmed")
      .map((item) => ({ item, title: byIndex.get(item.index) ?? item.fileName ?? "" }));
  });
  const [admission, setAdmission] = useState<CloudAdmissionItem[] | null>(null);
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [pickingTorrent, setPickingTorrent] = useState(false);
  const [readingClipboard, setReadingClipboard] = useState(false);
  const [confirmedByReconcile, setConfirmedByReconcile] = useState(false);
  const [reconcileNotes, setReconcileNotes] = useState<Record<string, string>>({});
  const [choosingTarget, setChoosingTarget] = useState(false);
  const requestId = useRef<string | null>(null);
  const operationIds = useRef(new Map<number, string>());
  const submittedTitles = useRef(new Map<number, string>());
  const epoch = useRef(0);

  const locked = busy || admission !== null;
  const textLines = text.length === 0 ? [] : text.split(/\r?\n/);
  const lineCount = textLines.length;

  // MAG-1c: a handoff that arrives while the dialog is open appends its grant;
  // anything the user already typed or added stays untouched.
  useEffect(() => {
    const incoming = externalGrants ?? [];
    if (incoming.length === 0) return;
    setGrants((previous) => {
      const known = new Set(previous.map((row) => row.grantId));
      const added = incoming
        .filter((grant) => !known.has(grant.grantId))
        .map((grant) => ({ grantId: grant.grantId, kind: grant.kind ?? "magnet", displayName: grant.displayName }));
      return added.length === 0 ? previous : [...previous, ...added];
    });
  }, [externalGrants]);

  useEffect(() => {
    if (admission) return;
    const current = ++epoch.current;
    const lines = textLines.map((line, index) => ({ index, text: line }));
    const torrents = grants.flatMap((grant, offset) => grant.kind === "torrent"
      ? [{ index: lineCount + offset, grantId: grant.grantId }]
      : []);
    if (lines.length === 0 && torrents.length === 0) {
      setChecks([]);
      setChecking(false);
      setCheckError(null);
      return;
    }
    setChecking(true);
    setCheckError(null);
    const timer = window.setTimeout(() => {
      port.precheck({ expectedSessionId: sessionId, lines, torrents }).then(
        (result) => {
          if (epoch.current !== current) return;
          setChecks(result);
          setChecking(false);
        },
        (raw: unknown) => {
          if (epoch.current !== current) return;
          const failure = raw as CloudPortError;
          setChecking(false);
          if (failure.code === "session_changed") {
            onSessionChanged(failure, sessionId);
            return;
          }
          setCheckError(failure);
        },
      );
    }, 140);
    return () => window.clearTimeout(timer);
  }, [text, grants, sessionId, admission]);

  const checkFor = (index: number): LineCheck | undefined =>
    checks.find((check) => check.index === index);

  const rows: RowView[] = [];
  textLines.forEach((line, index) => {
    if (line.trim().length === 0) return;
    const check = checkFor(index);
    rows.push({
      key: `line-${index}`,
      index,
      title: line,
      hint: check?.displayHint ?? "",
      status: check?.status ?? "empty",
      kind: check?.kind === "magnet" ? "magnet" : "url",
      text: line,
    });
  });
  grants.forEach((grant, offset) => {
    rows.push({
      key: `grant-${grant.grantId}`,
      index: lineCount + offset,
      title: grant.displayName,
      hint: grant.kind === "torrent" ? labels.status.torrent_path
        : grant.kind === "magnet" ? labels.status.valid_magnet : labels.status.valid_url,
      status: grant.kind === "torrent" ? (checkFor(lineCount + offset)?.status ?? "torrent_path")
        : grant.kind === "magnet" ? "valid_magnet" : "valid_url",
      kind: grant.kind,
      grantId: grant.grantId,
      onRemove: locked ? undefined : () => setGrants((prev) => prev.filter((item) => item.grantId !== grant.grantId)),
    });
  });
  const submittable = rows.filter((row) => isSubmittableLine(row.status));
  const duplicated = rows.filter((row) => row.status === "duplicate").length;
  const invalid = rows.filter((row) => ["invalid_format", "unsupported"].includes(row.status)).length;

  async function pickTorrent() {
    if (locked || pickingTorrent) return;
    setPickingTorrent(true);
    setError(null);
    try {
      const picked = await port.pickTorrent({ expectedSessionId: sessionId });
      if (picked.cancelled || !picked.grantId || !picked.displayName) return;
      setGrants((prev) => [...prev, {
        grantId: picked.grantId!,
        kind: "torrent",
        displayName: picked.displayName!,
      }]);
    } catch (raw) {
      const failure = raw as CloudPortError;
      if (failure.code === "session_changed") onSessionChanged(failure, sessionId);
      else setError(failure);
    } finally {
      setPickingTorrent(false);
    }
  }

  async function readClipboard() {
    if (locked || readingClipboard) return;
    setReadingClipboard(true);
    setClipboardNotice(null);
    setError(null);
    try {
      const found = await port.readClipboardMagnet({ expectedSessionId: sessionId });
      if (!found) {
        setClipboardNotice(labels.clipboardEmpty);
        return;
      }
      setClipboard(found);
    } catch (raw) {
      const failure = raw as CloudPortError;
      if (failure.code === "session_changed") onSessionChanged(failure, sessionId);
      else setError(failure);
    } finally {
      setReadingClipboard(false);
    }
  }

  function acceptClipboard() {
    if (!clipboard) return;
    setGrants((prev) => [...prev, {
      grantId: clipboard.grantId,
      kind: clipboard.kind ?? "magnet",
      displayName: labels.clipboardRowName,
    }]);
    setClipboard(null);
  }

  function operationIdFor(index: number): string {
    const existing = operationIds.current.get(index);
    if (existing) return existing;
    const created = newRequestId();
    operationIds.current.set(index, created);
    return created;
  }

  async function submit() {
    if (locked || submittable.length === 0) return;
    if (onSubmitLinks) {
      onSubmitLinks({
        target,
        lines: submittable.map((row) => ({
          index: row.index,
          kind: row.kind,
          ...(row.grantId ? { grantId: row.grantId } : { text: row.text }),
          displayName: row.title,
        })),
      });
      return;
    }
    setBusy(true);
    setError(null);
    setRefusal(null);
    const id = requestId.current ?? newRequestId();
    requestId.current = id;
    submittedTitles.current = new Map(submittable.map((row) => [row.index, row.title]));
    const lines: CloudCreateLineInput[] = submittable.map((row) => row.kind === "torrent"
      ? { index: row.index, kind: "torrent", grantId: row.grantId, operationId: operationIdFor(row.index) }
      : (row.kind === "magnet" || row.kind === "url") && row.grantId
        ? { index: row.index, kind: row.kind, grantId: row.grantId, operationId: operationIdFor(row.index) }
        : { index: row.index, kind: row.kind, text: row.text, operationId: operationIdFor(row.index) });
    try {
      const items = await port.createTasks({
        expectedSessionId: sessionId,
        requestId: id,
        targetFolderId: target.id,
        lines,
      });
      const code = items.map((item) => driveSpaceCode(item.errorCode)).find((found) => found !== null);
      if (code) {
        // SPC-B03/B04: only lines surely not sent stay; a duplicate of a settled or unknown line leaves with it.
        const confirmed = items.filter((item) => item.outcome === "confirmed");
        const unknown = items.filter((item) => item.outcome === "outcome_unknown");
        const settled = new Set([...confirmed, ...unknown].map((item) => item.index));
        const keepRows = submittable.filter((row) => !settled.has(row.index));
        const settledTexts = new Set(textLines
          .filter((_, index) => settled.has(index))
          .map((line) => line.trim().toLowerCase()));
        setText(textLines
          .filter((line, index) => !settled.has(index)
            && !(checkFor(index)?.status === "duplicate" && settledTexts.has(line.trim().toLowerCase())))
          .join("\n"));
        setGrants((previous) => previous.filter((grant) => {
          const row = rows.find((candidate) => candidate.grantId === grant.grantId);
          return !row || !settled.has(row.index);
        }));
        const titles = submittedTitles.current;
        setUnknownResults((previous) => {
          const merged = new Map(previous.map((entry) => [entry.item.operationId, entry]));
          for (const item of unknown) {
            merged.set(item.operationId, { item, title: titles.get(item.index) ?? "" });
          }
          return [...merged.values()];
        });
        requestId.current = null;
        operationIds.current.clear();
        setAdmission(null);
        setRefusal({ code, done: confirmed.length, remaining: keepRows.length });
        onCreated(items);
        return;
      }
      setRefusal(null);
      setAdmission(items);
      onCreated(items);
    } catch (raw) {
      const failure = raw as CloudPortError;
      if (failure.code === "session_changed") onSessionChanged(failure, sessionId);
      else setError(failure);
    } finally {
      setBusy(false);
    }
  }

  async function reconcile(item: CloudAdmissionItem) {
    if (onReconcileItem) {
      onReconcileItem(item.operationId);
      return;
    }
    if (reconciling) return;
    setReconciling(item.operationId);
    try {
      const result = await port.reconcileSubmission({
        expectedSessionId: sessionId,
        operationId: item.operationId,
      });
      const update = (entry: CloudAdmissionItem): CloudAdmissionItem => entry.operationId === item.operationId
        ? {
            ...entry,
            outcome: (result.outcome === "unknown" ? "outcome_unknown" : result.outcome) as CloudAdmissionItem["outcome"],
            taskId: result.taskId ?? entry.taskId,
            errorCode: result.outcome === "unknown" ? entry.errorCode : null,
          }
        : entry;
      if (admission?.some((entry) => entry.operationId === item.operationId)) {
        const updated = admission.map(update);
        setAdmission(updated);
        if (result.outcome === "confirmed") {
          setConfirmedByReconcile(true);
          onCreated(updated);
        }
      }
      if (unknownResults.some((entry) => entry.item.operationId === item.operationId)) {
        const updated = unknownResults.map((entry) => entry.item.operationId === item.operationId
          ? { ...entry, item: update(entry.item) }
          : entry);
        setUnknownResults(updated);
        if (result.outcome === "confirmed") onCreated(updated.map((entry) => entry.item));
      }
      setReconcileNotes((prev) => ({
        ...prev,
        [item.operationId]: result.outcome === "confirmed"
          ? labels.reconcileConfirmed
          : result.outcome === "failed"
            ? labels.reconcileFailed
            : labels.reconcileUnknown,
      }));
    } catch (raw) {
      const failure = raw as CloudPortError;
      if (failure.code === "session_changed") onSessionChanged(failure, sessionId);
      else setReconcileNotes((prev) => ({ ...prev, [item.operationId]: resolveMessage(failure.messageKey) }));
    } finally {
      setReconciling(null);
    }
  }

  const confirmed = admission?.filter((item) => item.outcome === "confirmed") ?? [];
  const errorCode = driveSpaceCode(error);
  const titleFor = (index: number) =>
    submittedTitles.current.get(index) ?? rows.find((row) => row.index === index)?.title ?? "";
  const results: UnknownResult[] = [
    ...unknownResults,
    ...(admission?.map((item) => ({ item, title: titleFor(item.index) })) ?? []),
  ];
  const renderResults = (entries: UnknownResult[]) => (
    <div className="mp-cloud-results" role="region" aria-label={labels.resultsTitle}>
      <h3>{labels.resultsTitle}</h3>
      <ul>
        {entries.map(({ item, title }) => (
          <li key={item.operationId} className="mp-cloud-result" data-outcome={item.outcome}>
            <Truncate className="mp-cloud-result-name" text={title} />
            <span className="mp-cloud-result-outcome">
              {item.outcome === "confirmed" ? labels.outcomeConfirmed
                : item.outcome === "failed" ? labels.outcomeFailed : labels.outcomeUnknown}
              {item.errorCode ? ` · ${resolveMessage(labels.errorKey(item.errorCode))}` : ""}
            </span>
            {item.outcome === "outcome_unknown" && canReconcile ? (
              <Button variant="secondary" size="sm" pending={reconciling === item.operationId}
                onClick={() => void reconcile(item)}>{labels.reconcile}</Button>
            ) : null}
            {reconcileNotes[item.operationId] ? (
              <small className="mp-cloud-reconcile-note">{reconcileNotes[item.operationId]}</small>
            ) : null}
          </li>
        ))}
      </ul>
      {entries.some(({ item }) => item.outcome === "outcome_unknown")
        ? <InlineNotice tone="warning" message={labels.unknownNotice} /> : null}
    </div>
  );

  const pickerLabels = folderPickerLabels(zhCN.files, {
    title: labels.chooseTarget,
    confirmLabel: labels.useTarget,
    rootLabel: labels.root,
    cancelLabel: labels.cancel,
  });

  return (
    <>
      <Dialog open closeDisabled={busy} pending={busy} closeLabel={zhCN.common.close} dirty={text.length > 0 || grants.length > 0}
        title={<h2 id="cloud-create-title">{labels.createDialogTitle}</h2>} labelledBy="cloud-create-title"
        footer={admission ? <>
          <Button variant="secondary" onClick={onClose}>{labels.done}</Button>
          {confirmed.length > 0 ? <Button data-dialog-confirm variant="primary" onClick={() => {
            const ids = confirmed.map((item) => item.taskId);
            if (confirmedByReconcile) onOpenTasks(ids, "active");
            else onOpenTasks(ids);
          }}>{labels.viewTasks}</Button> : null}
        </> : <>
          <Button variant="secondary" disabled={busy} data-dialog-cancel>{labels.cancel}</Button>
          <Button data-dialog-confirm variant="primary" disabled={checking || submittable.length === 0} pending={busy} onClick={() => void submit()}>
            {labels.submit(submittable.length)}
          </Button>
        </>}
        className="mp-cloud-dialog" originElement={originElement} onClose={onClose}>
        <div className="mp-dialog-body">
        <div className="mp-cloud-target">
          <Icon name="folder" size={20} />
          <div><small>{labels.target}</small><span>{labels.targetPath(target.name)}</span></div>
          {listFolders && !locked ? (
            <Button variant="secondary" disabled={busy} onClick={() => setChoosingTarget(true)}>{labels.change}</Button>
          ) : null}
        </div>
        <label className="mp-cloud-lines">
          <span>{labels.linesLabel}</span>
          <Textarea
            ref={textareaRef}
            className="mp-cloud-textarea"
            aria-label={labels.linesLabel}
            value={text}
            readOnly={locked}
            rows={3}
            placeholder={labels.placeholder}
            disabled={busy}
            onChange={(event) => setText(event.currentTarget.value)}
          />
          <small>{labels.supportedTypesHint}</small>
        </label>
        <div className="mp-cloud-actions">
          <Button variant="secondary" size="sm" disabled={locked} pending={pickingTorrent} onClick={() => void pickTorrent()}>
            <Icon name="plus" size={16} /><span>{labels.addTorrent}</span>
          </Button>
          <Button variant="secondary" size="sm" disabled={locked} pending={readingClipboard} onClick={() => void readClipboard()}>
            <Icon name="copy" size={16} /><span>{labels.readClipboard}</span>
          </Button>
        </div>
        {clipboardNotice ? <InlineNotice tone="info" message={clipboardNotice} /> : null}
        {clipboard ? (
          <div className="mp-cloud-clipboard" role="group" aria-label={labels.clipboardTitle}>
            <div>
              <strong>{labels.clipboardTitle}</strong>
              <small>{clipboard.displayHint} · {labels.clipboardHint}</small>
            </div>
            <div className="mp-cloud-clipboard-actions">
              <Button variant="secondary" size="sm" onClick={() => setClipboard(null)}>{labels.clipboardCancel}</Button>
              <Button variant="primary" size="sm" onClick={acceptClipboard}>{labels.clipboardAdd}</Button>
            </div>
          </div>
        ) : null}
        {rows.length > 0 ? (
          <ul className="mp-cloud-rows" aria-label={labels.linesLabel}>
            {rows.map((row) => {
              // LC-11: status, hint and the title of a clipboard row can all name the same kind; say it once.
              const details = [...new Set([labels.status[row.status], row.hint])]
                .filter((part) => part && !(row.grantId && row.title.includes(part))).join(" · ");
              return (
              <li key={row.key} className="mp-cloud-row" data-status={row.status}>
                <Icon name={row.kind === "torrent" ? "archive" : row.kind === "magnet" ? "download" : "other"} size={16} />
                <Truncate as="span" className="mp-cloud-row-text" title={row.title}>
                  <Truncate.Part as="span">{row.title}</Truncate.Part>
                  {details ? <Truncate.Part as="small">{details}</Truncate.Part> : null}
                </Truncate>
                {row.onRemove ? (
                  <IconButton size="sm" tone="danger" className="mp-press"
                    label={labels.removeRow(row.title)} onClick={row.onRemove}>
                    <Icon name="x" size={16} />
                  </IconButton>
                ) : null}
              </li>
              );
            })}
          </ul>
        ) : null}
        <p className="mp-cloud-summary" aria-live="polite">
          {checking ? labels.checking : labels.validSummary(submittable.length, duplicated, invalid)}
        </p>
        {checkError ? <InlineNotice tone="error" message={resolveMessage(checkError.messageKey)} /> : null}
        <SpaceShortfallHint
          needBytes={knownTotalBytes(submittable.map((row) => checkFor(row.index)?.sizeBytes ?? null))}
          labels={zhCN.driveSpace}
        />
        {refusal ? (
          <SpaceNotice code={refusal.code} labels={zhCN.driveSpace} fullWidth
            undone={zhCN.driveSpace.undone.links(refusal.done, refusal.remaining)} />
        ) : null}
        {error ? (
          errorCode
            ? <SpaceNotice code={errorCode} labels={zhCN.driveSpace} fullWidth
              undone={zhCN.driveSpace.undone.links(0, submittable.length)} />
            : <InlineNotice tone="error" message={resolveMessage(error.messageKey)} />
        ) : null}
        {results.length > 0 ? renderResults(results) : null}
        </div>
      </Dialog>
      {choosingTarget && listFolders ? (
        <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId={sessionId}
          labels={pickerLabels} listFolders={listFolders}
          originElement={null}
          onClose={() => setChoosingTarget(false)}
          onConfirm={(picked) => {
            setChoosingTarget(false);
            onTargetChange(picked);
          }} />
      ) : null}
    </>
  );
}
