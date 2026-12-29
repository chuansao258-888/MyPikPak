import { useEffect, useRef, useState } from "react";
import { Button, Dialog, FolderPickerDialog, Icon, IconButton, InlineNotice, SpaceNotice, SpaceShortfallHint, Textarea } from "../../../components";
import { useAutoGrowTextarea } from "../../../components/useAutoGrowTextarea";
import { Truncate } from "../../../components/Truncate";
import type { PickerFolder } from "../../../components";
import { driveSpaceCode, knownTotalBytes } from "../../../domain/driveSpace";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type {
  ClipboardMagnet,
  CloudAdmissionItem,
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
  onSubmitLinks: (input: { target: CloudTarget; lines: CloudCreateSubmitLine[] }) => void;
  /** LC-124 R3/R4: restores failed/unknown lines and their reasons from a saved record. */
  initialState?: CloudCreateInitialState;
  /** LC-124 R8: reconcile an unknown line without resubmitting. */
  onReconcileItem?: (operationId: string) => void;
  onClose: () => void;
  onCreated: (items: CloudAdmissionItem[]) => void;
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
  /** False while `checks` answers for older lines: such an answer never decides what is sent. */
  const [linesKnown, setLinesKnown] = useState(true);
  const [checkError, setCheckError] = useState<CloudPortError | null>(null);
  const [clipboard, setClipboard] = useState<ClipboardMagnet | null>(null);
  const [clipboardNotice, setClipboardNotice] = useState<string | null>(null);
  const [error, setError] = useState<CloudPortError | null>(null);
  const [unknownResults, setUnknownResults] = useState<UnknownResult[]>(() => {
    if (!initialState) return [];
    const byIndex = new Map(initialState.lines.map((line) => [line.index, line.displayName]));
    return initialState.items
      .filter((item) => item.outcome !== "confirmed")
      .map((item) => ({ item, title: byIndex.get(item.index) ?? item.fileName ?? "" }));
  });
  const [reconciling, setReconciling] = useState<string | null>(null);
  const [pickingTorrent, setPickingTorrent] = useState(false);
  const [readingClipboard, setReadingClipboard] = useState(false);
  const [reconcileNotes, setReconcileNotes] = useState<Record<string, string>>({});
  const [choosingTarget, setChoosingTarget] = useState(false);
  const epoch = useRef(0);

  const textLines = text.length === 0 ? [] : text.split(/\r?\n/);
  const lineCount = textLines.length;
  const refusal = (() => {
    if (!initialState) return null;
    const code = initialState.items.map((item) => driveSpaceCode(item.errorCode)).find((found) => found !== null);
    if (!code) return null;
    const done = initialState.items.filter((item) => item.outcome === "confirmed").length;
    const settled = new Set(
      initialState.items
        .filter((item) => item.outcome === "confirmed" || item.outcome === "outcome_unknown")
        .map((item) => item.index),
    );
    const remaining = initialState.lines.filter((line) => !settled.has(line.index)).length;
    return { code, done, remaining };
  })();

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
    const current = ++epoch.current;
    const lines = textLines.map((line, index) => ({ index, text: line }));
    const torrents = grants.flatMap((grant, offset) => grant.kind === "torrent"
      ? [{ index: lineCount + offset, grantId: grant.grantId }]
      : []);
    if (lines.length === 0 && torrents.length === 0) {
      setChecks([]);
      setLinesKnown(true);
      setCheckError(null);
      return;
    }
    setLinesKnown(false);
    setCheckError(null);
    const timer = window.setTimeout(() => {
      port.precheck({ expectedSessionId: sessionId, lines, torrents }).then(
        (result) => {
          if (epoch.current !== current) return;
          setChecks(result);
          setLinesKnown(true);
        },
        (raw: unknown) => {
          if (epoch.current !== current) return;
          const failure = raw as CloudPortError;
          setLinesKnown(true);
          if (failure.code === "session_changed") {
            onSessionChanged(failure, sessionId);
            return;
          }
          setCheckError(failure);
        },
      );
    }, 140);
    return () => window.clearTimeout(timer);
  }, [text, grants, sessionId]);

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
      onRemove: () => setGrants((prev) => prev.filter((item) => item.grantId !== grant.grantId)),
    });
  });
  const submittable = rows.filter((row) => isSubmittableLine(row.status));
  const duplicated = rows.filter((row) => row.status === "duplicate").length;
  const invalid = rows.filter((row) => ["invalid_format", "unsupported"].includes(row.status)).length;

  async function pickTorrent() {
    if (pickingTorrent) return;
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
    if (readingClipboard) return;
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

  function submit() {
    if (!linesKnown || submittable.length === 0) return;
    onSubmitLinks({
      target,
      lines: submittable.map((row) => ({
        index: row.index,
        kind: row.kind,
        ...(row.grantId ? { grantId: row.grantId } : { text: row.text }),
        displayName: row.title,
      })),
    });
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

  const errorCode = driveSpaceCode(error);
  const results: UnknownResult[] = unknownResults;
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
      <Dialog open closeLabel={zhCN.common.close} dirty={text.length > 0 || grants.length > 0}
        title={<h2 id="cloud-create-title">{labels.createDialogTitle}</h2>} labelledBy="cloud-create-title"
        footer={<>
          <Button variant="secondary" data-dialog-cancel>{labels.cancel}</Button>
          <Button data-dialog-confirm variant="primary" disabled={!linesKnown || submittable.length === 0} onClick={submit}>
            {labels.submit(submittable.length)}
          </Button>
        </>}
        className="mp-cloud-dialog" originElement={originElement} onClose={onClose}>
        <div className="mp-dialog-body">
        <div className="mp-cloud-target">
          <Icon name="folder" size={20} />
          <div><small>{labels.target}</small><span>{labels.targetPath(target.name)}</span></div>
          {listFolders ? (
            <Button variant="secondary" onClick={() => setChoosingTarget(true)}>{labels.change}</Button>
          ) : null}
        </div>
        <label className="mp-cloud-lines">
          <span>{labels.linesLabel}</span>
          <Textarea
            ref={textareaRef}
            className="mp-cloud-textarea"
            aria-label={labels.linesLabel}
            value={text}
            rows={3}
            placeholder={labels.placeholder}
            onChange={(event) => setText(event.currentTarget.value)}
          />
          <small>{labels.supportedTypesHint}</small>
        </label>
        <div className="mp-cloud-actions">
          <Button variant="secondary" size="sm" pending={pickingTorrent} onClick={() => void pickTorrent()}>
            <Icon name="plus" size={16} /><span>{labels.addTorrent}</span>
          </Button>
          <Button variant="secondary" size="sm" pending={readingClipboard} onClick={() => void readClipboard()}>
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
          {linesKnown ? labels.validSummary(submittable.length, duplicated, invalid) : labels.checking}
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
