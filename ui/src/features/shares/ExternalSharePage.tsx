import { useEffect, useRef, useState } from "react";
import { BackButton, BatchResultNotice, Button, EmptyState, FolderPickerDialog, FormField, Icon, InlineNotice, LoadingState, PageHeader, SpaceNotice, SpaceShortfallHint } from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { driveSpaceCode, knownTotalBytes } from "../../domain/driveSpace";
import { formatByteSize } from "../../domain/format";
import { newRequestId } from "../../domain/id";
import { batchResultLabels, resolveMessage, zhCN } from "../../locales/zh-CN";
import { shares as copy } from "../../locales/zh-CN/shares";
import type { BatchItemResult, DrivePort, DrivePortError } from "../files";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import { useSavedNotice } from "./hooks/useSavedNotice";
import type { ResolveShare, SessionChanged, ShareFolderList, SharePort } from "./state/types";

interface ExternalShareProps {
  shareCode: string;
  sessionId: string;
  /** FE-NAV-04: a passcode carried from ShareCodeDialog / clipboard. */
  initialPasscode?: string;
  port: SharePort;
  listFolders?: ShareFolderList;
  onBack: () => void;
  onOpenFolder?: (folderId: string | null, name: string) => void;
  moveEntries?: DrivePort["moveEntries"];
  onContentRevision: () => void;
  onSessionChanged?: SessionChanged;
  /** §2.2/§9: the shell owns transient T2 feedback; this page never owns a toast timer. */
  onPublishFeedback?: (message: string, action: { label: string; onClick: () => void }) => void;
}

interface Batch {
  key: number;
  target: string | null;
  targetName: string;
  results: BatchItemResult[];
  receipt: string | null;
  landed?: { id: string | null; name: string } | null;
}

export function ExternalSharePage({ shareCode, sessionId, initialPasscode, port, listFolders, onBack, onOpenFolder, moveEntries, onContentRevision, onSessionChanged, onPublishFeedback }: ExternalShareProps) {
  const [resolved, setResolved] = useState<ResolveShare | null>(null);
  const [passcode, setPasscode] = useState(initialPasscode ?? "");
  const [acceptedPasscode, setAcceptedPasscode] = useState<string | null>(null);
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [picker, setPicker] = useState<{ origin: HTMLElement | null } | null>(null);
  const [batch, setBatch] = useState<Batch | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [resolveVersion, setResolveVersion] = useState(0);
  const running = useRef(false);
  const scope = useRef(0);
  const batchKey = useRef(0);
  const notice = useSavedNotice({
    sessionId,
    onOpenFolder,
    publish: onPublishFeedback,
    moveEntries,
    onContentRevision,
  });

  const showResolved = (value: ResolveShare) => {
    setResolved(value);
    // UI-66: with one single item there is nothing to choose.
    if (value.status === "ok" && value.snapshot.items.length === 1) setSelected([value.snapshot.items[0]!.id]);
  };

  useEffect(() => {
    const expected = ++scope.current;
    setResolved(null);
    setAcceptedPasscode(null);
    setPasscode(initialPasscode ?? "");
    setSelected([]);
    setError(null);
    setBatch(null);
    setPicker(null);
    setPending(false);
    running.current = false;
    void port.resolve?.({ shareCode, passcode: initialPasscode, expectedSessionId: sessionId }).then((value) => {
      if (scope.current === expected) {
        showResolved(value);
        if (value.status === "ok" && initialPasscode) setAcceptedPasscode(initialPasscode);
      }
    }, (failure) => {
      if (scope.current === expected) setError(shareError(failure, sessionId, onSessionChanged));
    });
    return () => { scope.current += 1; };
  }, [shareCode, sessionId, initialPasscode, port, resolveVersion, onSessionChanged]);

  const unlock = async () => {
    if (!passcode || !port.resolve || running.current) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setPasscodeError(null);
    try {
      const value = await port.resolve({ shareCode, passcode, expectedSessionId: sessionId });
      if (scope.current !== expected) return;
      showResolved(value);
      if (value.status === "ok") setAcceptedPasscode(passcode);
      if (value.status === "passcode_required") setPasscodeError(copy.external.passcodeRequired);
    } catch (failure) {
      if (scope.current !== expected) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      setPasscodeError(resolveMessage(parsed.messageKey));
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  const items = resolved?.status === "ok" ? resolved.snapshot.items : [];

  const save = async (itemIds: string[], target: string | null, previous: BatchItemResult[] = [], targetName: string = copy.external.picker.rootLabel) => {
    if (!port.save || !itemIds.length || running.current || batch?.receipt) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setPicker(null);
    setError(null);
    try {
      const result = await port.save({ expectedSessionId: sessionId, requestId: newRequestId(),
        shareCode, passcode: acceptedPasscode, itemIds, targetFolderId: target });
      if (scope.current !== expected) return;
      const results = [...previous.filter((item) => !itemIds.includes(item.entryId)), ...result.results];
      const succeededIds = new Set(result.results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId));
      if (succeededIds.size > 0) setSelected((current) => current.filter((id) => !succeededIds.has(id)));
      const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? null;
      setBatch(results.some((item) => item.outcome !== "succeeded") ? { key: ++batchKey.current, target, targetName, results, receipt, landed: result.landedFolder } : null);
      if (result.savedCount > 0) onContentRevision();
      if (results.every((item) => item.outcome === "succeeded")) {
        if (result.moveFailed) notice.setFailed({ landing: result.landedFolder, target: { id: target, name: targetName }, ids: result.createdIds });
        else notice.show(result.landedFolder);
        setSelected([]);
      }
    } catch (failure) {
      if (scope.current !== expected) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile" && parsed.operationId) {
        const results: BatchItemResult[] = [
          ...previous.filter((item) => !itemIds.includes(item.entryId)),
          ...items.filter((item) => itemIds.includes(item.id)).map((item) => ({
            entryId: item.id, name: item.name, outcome: "unknown" as const, operationId: parsed.operationId,
          })),
        ];
        setBatch({ key: ++batchKey.current, target, targetName, results, receipt: parsed.operationId });
      } else setError(parsed);
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  const reconcile = async () => {
    if (!batch?.receipt || running.current) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setError(null);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: batch.receipt });
      if (scope.current !== expected) return;
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const results = batch.results.map((item) => observed.get(item.entryId) ?? item);
      const reconciled = new Set(outcome.results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId));
      if (reconciled.size > 0) setSelected((current) => current.filter((id) => !reconciled.has(id)));
      const unresolved = results.some((item) => item.outcome === "unknown");
      const hasFailures = results.some((item) => item.outcome === "failed");
      setBatch(unresolved || hasFailures ? { ...batch, results, receipt: unresolved ? batch.receipt : null } : null);
      if (outcome.results.some((item) => item.outcome === "succeeded")) onContentRevision();
      if (!unresolved && !hasFailures) {
        notice.showReconciled(batch.landed ?? null);
        setSelected([]);
      }
    } catch (failure) {
      if (scope.current === expected) setError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      if (scope.current === expected) { running.current = false; setPending(false); }
    }
  };

  const canSave = resolved?.status === "ok" && Boolean(listFolders && port.save);
  const cannotSaveNow = !selected.length || pending || notice.pending || Boolean(batch);
  const refusalCode = driveSpaceCode(error);
  const batchCode = batch
    ? batch.results.map((item) => driveSpaceCode(item.code)).find((code) => code !== null) ?? null
    : null;
  const unsaved = batch?.results.filter((item) => item.outcome !== "succeeded").length ?? 0;
  const chosenBytes = knownTotalBytes(items.filter((item) => selected.includes(item.id))
    .map((item) => item.kind === "folder" ? null : item.sizeBytes));
  const page = useRef<HTMLDivElement>(null);
  const pageMenu = usePagePanel({
    page, menuLabel: copy.external.blankMenuLabel, onBack,
    commands: [
      { id: "back", icon: "chevron-left", label: copy.external.backToFiles, onSelect: onBack },
      refreshCommand({ label: copy.refresh, disabled: pending || (!resolved && !error), onSelect: () => setResolveVersion((n) => n + 1) }),
      selectAllCommand({ ids: items.map((item) => item.id), selectedIds: selected, onChange: setSelected, label: zhCN.shell.components.selectAllLabel }),
      canSave && { id: "save", icon: "download", label: copy.external.saveToDrive, disabled: cannotSaveNow, onSelect: (origin) => setPicker({ origin }) },
    ],
  });

  return <div className="mp-external-share mp-page" ref={page}>
    <PageHeader
      pinned
      leading={<BackButton label={copy.external.backToFiles} onClick={onBack} />}
      className="mp-share-page-header"
      title={copy.external.title}
      meta={copy.external.meta}
      rightSlot={canSave ? (
        <Button variant="primary" size="sm" className="mp-external-save"
          disabled={cannotSaveNow}
          onClick={(event) => setPicker({ origin: event.currentTarget })}>{copy.external.saveToDrive}</Button>
      ) : null}
    />
    {selected.length > 0 ? <SpaceShortfallHint className="mp-external-shortfall" needBytes={chosenBytes} labels={zhCN.driveSpace} /> : null}
    {!resolved && !error ? <LoadingState label={copy.external.loading} /> : null}
    {resolved?.status === "passcode_required" ? <form className="mp-external-passcode" onSubmit={(event) => {
      event.preventDefault(); void unlock();
    }}>
      <FormField label={copy.external.passcodeLabel} type="password" value={passcode} onChange={setPasscode} error={passcodeError} />
      <Button type="submit" variant="primary" pending={pending} disabled={!passcode || pending}>{copy.external.viewFiles}</Button>
    </form> : null}
    {resolved?.status === "unavailable" ? <EmptyState icon="alert" title={copy.external.unavailable[resolved.reason]} description={copy.external.unavailableDesc} /> : null}
    {resolved?.status === "ok" ? <ul className="mp-external-items" aria-label={resolved.snapshot.titleLabel ?? copy.external.filesAria}>
      {items.map((item) => <li key={item.id}>
        <Button variant="row" className="mp-external-item" aria-pressed={selected.includes(item.id)}
          onClick={() => setSelected((current) => current.includes(item.id) ? current.filter((id) => id !== item.id) : [...current, item.id])}>
          <Icon name={item.kind === "folder" ? "folder" : "doc"} />
          <strong>{item.name}</strong><small className="mp-external-item-status">{copy.external.previewable}</small>
          <small>{formatByteSize(item.sizeBytes, item.kind === "folder" ? "folder" : "file", "—")}</small>
        </Button>
      </li>)}
    </ul> : null}
    {notice.failed ? <InlineNotice tone="warning" message={notice.warning!}
      action={notice.failed.ids.length && moveEntries ? <Button variant="secondary" pending={notice.pending} disabled={notice.pending} onClick={() => void notice.retry()}>{copy.external.retryMove}</Button> : notice.failed.landing && onOpenFolder ? <Button variant="secondary" onClick={() => onOpenFolder(notice.failed!.landing!.id, notice.failed!.landing!.name)}>{copy.external.openFolder}</Button> : undefined} /> : null}
    {refusalCode ? <SpaceNotice code={refusalCode} labels={zhCN.driveSpace} fullWidth
      undone={selected.length > 0 ? zhCN.driveSpace.undone.saved(selected.length) : undefined} /> : null}
    {!refusalCode ? <ShareFeedback error={error} onReload={() => { onContentRevision(); onBack(); }} /> : null}
    {!resolved && error?.retry === "manual" ? <div>
      <Button variant="secondary" onClick={() => setResolveVersion((n) => n + 1)}>{copy.external.retryRead}</Button>
    </div> : null}
    {picker && listFolders ? <FolderPickerDialog open mode="copy" sourceIds={selected} sessionId={sessionId}
      labels={copy.external.picker} listFolders={listFolders} originElement={picker.origin}
      onClose={() => setPicker(null)}
      onConfirm={(target) => void save(selected, target.id, [], target.name)} /> : null}
    {batchCode ? (
      <SpaceNotice key={`space-${batch?.key}`} code={batchCode} labels={zhCN.driveSpace} fullWidth
        undone={zhCN.driveSpace.undone.saved(unsaved)} />
    ) : null}
    {batch ? <BatchResultNotice key={batch.key} results={batch.results} {...batchResultLabels}
      closeLabel={copy.external.close}
      onRetryFailed={!pending && !batch.receipt && !batch.results.some((item) => item.outcome === "unknown")
        ? (failed) => void save(failed.map((item) => item.entryId), batch.target, batch.results, batch.targetName) : undefined}
      onReconcile={batch.receipt && !pending ? () => void reconcile() : undefined}
      onClose={() => { if (!batch.results.some((item) => item.outcome === "unknown")) setBatch(null); else onBack(); }} /> : null}
    {pageMenu}
  </div>;
}
