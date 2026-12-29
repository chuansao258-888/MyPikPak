import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BackButton,
  BatchResultNotice,
  Button,
  EmptyState,
  FolderPickerDialog,
  FormField,
  Icon,
  IconButton,
  InlineNotice,
  LoadingState,
  PageHeader,
  SelectAllButton,
  SpaceNotice,
  SpaceShortfallHint,
  ViewToggle,
  type CollectionViewMode,
} from "../../components";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../components/page";
import { useShortcut } from "../../components/shortcuts";
import { driveSpaceCode, knownTotalBytes } from "../../domain/driveSpace";
import { newRequestId } from "../../domain/id";
import { parseSharedEntryId } from "../../domain/shareView";
import { batchResultLabels, resolveMessage, zhCN } from "../../locales/zh-CN";
import { shares as copy } from "../../locales/zh-CN/shares";
import type { BatchItemResult, DrivePort, DrivePortError } from "../files";
import { ShareFeedback, shareError } from "./components/ShareFeedback";
import { SharedFiles, canPreviewSharedFile } from "./components/SharedFiles";
import { useSavedNotice } from "./hooks/useSavedNotice";
import { useSharedFolder } from "./hooks/useSharedFolder";
import type { ResolveShare, SessionChanged, SharedFile, ShareFolderList, SharePort } from "./state/types";

interface ExternalShareProps {
  shareCode: string;
  sessionId: string;
  /** FE-NAV-04: a passcode carried from ShareCodeDialog / clipboard. */
  initialPasscode?: string;
  port: SharePort;
  listFolders?: ShareFolderList;
  onBack: () => void;
  onOpenFolder?: (folderId: string | null, name: string) => void;
  onOpenMedia?: (entry: SharedFile) => void;
  saveSharedRequest?: { token: number; entryId: string } | null;
  onSaveSharedRequestConsumed?: () => void;
  moveEntries?: DrivePort["moveEntries"];
  onContentRevision: () => void;
  onSessionChanged?: SessionChanged;
  /** §2.2/§9: the shell owns transient T2 feedback; this page never owns a toast timer. */
  onPublishFeedback?: (message: string, action: { label: string; onClick: () => void }) => void;
}

const SHARE_SAVE_MAX = 2_000;

interface Batch {
  key: number;
  target: string | null;
  targetName: string;
  results: BatchItemResult[];
  receipt: string | null;
  landed?: { id: string | null; name: string } | null;
}

export function ExternalSharePage({
  shareCode,
  sessionId,
  initialPasscode,
  port,
  listFolders,
  onBack,
  onOpenFolder,
  onOpenMedia,
  saveSharedRequest,
  onSaveSharedRequestConsumed,
  moveEntries,
  onContentRevision,
  onSessionChanged,
  onPublishFeedback,
}: ExternalShareProps) {
  const [resolved, setResolved] = useState<ResolveShare | null>(null);
  const [passcode, setPasscode] = useState(initialPasscode ?? "");
  const [acceptedPasscode, setAcceptedPasscode] = useState<string | null>(null);
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [viewMode, setViewMode] = useState<CollectionViewMode>("grid");
  const [picker, setPicker] = useState<{ origin: HTMLElement | null; itemIds?: string[]; itemNames?: string[] } | null>(null);
  const [unpreviewable, setUnpreviewable] = useState<SharedFile | null>(null);
  const [tooMany, setTooMany] = useState(false);
  const [foreignSave, setForeignSave] = useState(false);
  const [batch, setBatch] = useState<Batch | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<DrivePortError | null>(null);
  const [resolveVersion, setResolveVersion] = useState(0);
  const running = useRef(false);
  const scope = useRef(0);
  const batchKey = useRef(0);
  const lastSaveSharedToken = useRef(0);
  const knownHandlesRef = useRef<Set<string>>(new Set());
  const page = useRef<HTMLDivElement>(null);
  const notice = useSavedNotice({
    sessionId,
    onOpenFolder,
    publish: onPublishFeedback,
    moveEntries,
    onContentRevision,
  });

  const handleResolveAgain = useCallback(() => {
    setResolveVersion((n) => n + 1);
  }, []);

  useEffect(() => {
    knownHandlesRef.current = new Set();
  }, [shareCode, sessionId]);

  useEffect(() => {
    const expected = ++scope.current;
    setResolved(null);
    setAcceptedPasscode(null);
    setPasscode(initialPasscode ?? "");
    setSelected([]);
    setTooMany(false);
    setError(null);
    setBatch(null);
    setPicker(null);
    setPending(false);
    running.current = false;
    void port.resolve?.({ shareCode, passcode: initialPasscode, expectedSessionId: sessionId }).then((value) => {
      if (scope.current === expected) {
        if (value.status === "ok" && value.snapshot.handle) {
          knownHandlesRef.current.add(value.snapshot.handle);
        }
        setResolved(value);
        if (value.status === "ok" && initialPasscode) setAcceptedPasscode(initialPasscode);
      }
    }, (failure) => {
      if (scope.current === expected) setError(shareError(failure, sessionId, onSessionChanged));
    });
    return () => { scope.current += 1; };
  }, [shareCode, sessionId, initialPasscode, port, resolveVersion, onSessionChanged]);

  const rootItems = useMemo(
    () => (resolved?.status === "ok" ? resolved.snapshot.items : []),
    [resolved],
  );
  const shareHandle = resolved?.status === "ok" ? (resolved.snapshot.handle ?? null) : null;
  const shareTitle = resolved?.status === "ok" ? (resolved.snapshot.titleLabel ?? copy.external.title) : copy.external.title;

  const folder = useSharedFolder({
    sessionId,
    handle: shareHandle,
    title: shareTitle,
    rootLabel: copy.external.rootCrumb,
    initialItems: rootItems,
    port,
    containerRef: page,
    onSessionChanged,
    onHandleLost: handleResolveAgain,
  });

  useEffect(() => {
    setSelected([]);
    setUnpreviewable(null);
    setTooMany(false);
    setForeignSave(false);
  }, [folder.currentParentId]);

  useEffect(() => {
    if (selected.length > 0 && selected.length <= SHARE_SAVE_MAX) setTooMany(false);
  }, [selected.length]);

  useEffect(() => {
    if (!saveSharedRequest || saveSharedRequest.token === lastSaveSharedToken.current) return;
    if (resolved?.status === "passcode_required" || resolved?.status === "unavailable" || (!resolved && error)) {
      lastSaveSharedToken.current = saveSharedRequest.token;
      onSaveSharedRequestConsumed?.();
      return;
    }
    if (resolved?.status !== "ok") return;
    lastSaveSharedToken.current = saveSharedRequest.token;
    onSaveSharedRequestConsumed?.();
    const parsed = parseSharedEntryId(saveSharedRequest.entryId);
    const matchesHandle = parsed !== null && (
      knownHandlesRef.current.has(parsed.handle)
      || (shareHandle !== null && parsed.handle === shareHandle)
    );
    setForeignSave(!matchesHandle);
    if (!matchesHandle) return;
    if (!listFolders || !port.save) return;
    setUnpreviewable(null);
    setPicker({ origin: null, itemIds: [saveSharedRequest.entryId] });
  }, [saveSharedRequest, onSaveSharedRequestConsumed, resolved, error, shareHandle, listFolders, port.save]);

  const handleBack = useCallback(() => {
    if (resolved?.status === "ok" && folder.goUp()) return;
    onBack();
  }, [folder, onBack, resolved?.status]);

  useShortcut("share.external.back", "Escape", ({ event }) => {
    if (event.target instanceof HTMLElement && event.target.closest("input,textarea,select,[role='dialog'],[role='menu']")) return;
    event.preventDefault();
    handleBack();
  }, { enabled: !picker && !batch, allowInEditable: true, preventDefault: false });

  useEffect(() => {
    const onPointerUp = (event: PointerEvent) => {
      if (event.button === 3 && !picker && !batch) {
        event.preventDefault();
        handleBack();
      }
    };
    window.addEventListener("pointerup", onPointerUp);
    return () => {
      window.removeEventListener("pointerup", onPointerUp);
    };
  }, [batch, handleBack, picker]);

  const unlock = async () => {
    if (!passcode || !port.resolve || running.current) return;
    const expected = scope.current;
    running.current = true;
    setPending(true);
    setPasscodeError(null);
    try {
      const value = await port.resolve({ shareCode, passcode, expectedSessionId: sessionId });
      if (scope.current !== expected) return;
      if (value.status === "ok" && value.snapshot.handle) {
        knownHandlesRef.current.add(value.snapshot.handle);
      }
      setResolved(value);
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

  const items = folder.items;
  const effectiveSaveIds = useMemo(
    () => (selected.length > 0 ? selected : items.map((item) => item.id)),
    [items, selected],
  );

  const handleSaveClick = async (origin: HTMLElement | null) => {
    if (!port.save || running.current || notice.pending || batch) return;
    setTooMany(false);
    setError(null);
    let sourceItems = items;
    if (selected.length === 0 && folder.nextCursor) {
      const expected = scope.current;
      running.current = true;
      setPending(true);
      try {
        const loaded = await folder.loadAllRemaining(SHARE_SAVE_MAX);
        if (scope.current !== expected || !loaded) return;
        sourceItems = loaded;
      } catch {
        return;
      } finally {
        if (scope.current === expected) {
          running.current = false;
          setPending(false);
        }
      }
    }
    const byId = new Map(sourceItems.map((item) => [item.id, item]));
    const chosen = selected.length > 0
      ? selected.map((id) => byId.get(id)).filter((item): item is SharedFile => item !== undefined)
      : sourceItems;
    if (chosen.length === 0) return;
    if (chosen.length > SHARE_SAVE_MAX) {
      setTooMany(true);
      return;
    }
    setPicker({
      origin,
      itemIds: chosen.map((item) => item.id),
      itemNames: chosen.map((item) => item.name),
    });
  };

  const save = async (
    itemIds: string[],
    target: string | null,
    previous: BatchItemResult[] = [],
    targetName: string = copy.external.picker.rootLabel,
    explicitNames?: string[],
  ) => {
    if (!port.save || !itemIds.length || running.current || batch?.receipt) return;
    if (itemIds.length > SHARE_SAVE_MAX) {
      setPicker(null);
      setTooMany(true);
      return;
    }
    const expected = scope.current;
    const itemNames = explicitNames && explicitNames.length === itemIds.length
      ? explicitNames
      : (() => {
          const byId = new Map(items.map((item) => [item.id, item.name]));
          const names = itemIds.map((id) => byId.get(id) ?? "");
          return names.every((name) => name.length > 0) ? names : undefined;
        })();
    running.current = true;
    setPending(true);
    setPicker(null);
    setTooMany(false);
    setError(null);
    try {
      const result = await port.save({ expectedSessionId: sessionId, requestId: newRequestId(),
        shareCode, passcode: acceptedPasscode, itemIds, itemNames, targetFolderId: target });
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

  const handleOpenEntry = useCallback((entry: SharedFile) => {
    if (entry.kind === "folder") {
      setUnpreviewable(null);
      folder.openFolder(entry.id, entry.name);
      return;
    }
    if (canPreviewSharedFile(entry)) {
      setUnpreviewable(null);
      onOpenMedia?.(entry);
      return;
    }
    setUnpreviewable(entry);
  }, [folder, onOpenMedia]);

  const handleRefresh = useCallback(() => {
    if (resolved?.status === "ok" && shareHandle && port.browse) {
      folder.refresh();
      return;
    }
    setResolveVersion((n) => n + 1);
  }, [folder, port.browse, resolved?.status, shareHandle]);

  const pickerIds = picker?.itemIds ?? effectiveSaveIds;
  const pickerNames = picker?.itemNames;
  const canSave = resolved?.status === "ok" && Boolean(listFolders && port.save);
  const cannotSaveNow = !effectiveSaveIds.length || pending || notice.pending || Boolean(batch);
  const activeError = error ?? folder.error;
  const refusalCode = driveSpaceCode(activeError);
  const batchCode = batch
    ? batch.results.map((item) => driveSpaceCode(item.code)).find((code) => code !== null) ?? null
    : null;
  const unsaved = batch?.results.filter((item) => item.outcome !== "succeeded").length ?? 0;
  const chosenBytes = knownTotalBytes(items.filter((item) => effectiveSaveIds.includes(item.id))
    .map((item) => item.kind === "folder" ? null : item.sizeBytes));
  const itemIds = useMemo(() => items.map((item) => item.id), [items]);
  const pageMenu = usePagePanel({
    page, menuLabel: copy.external.blankMenuLabel, onBack: handleBack,
    commands: [
      { id: "back", icon: "chevron-left", label: copy.external.backToFiles, onSelect: handleBack },
      refreshCommand({ label: copy.refresh, disabled: pending || (!resolved && !activeError), onSelect: handleRefresh }),
      selectAllCommand({ ids: itemIds, selectedIds: selected, onChange: setSelected, label: zhCN.shell.components.selectAllLabel }),
      canSave && { id: "save", icon: "download", label: copy.external.saveToDrive, disabled: cannotSaveNow, onSelect: (origin) => void handleSaveClick(origin) },
    ],
  });

  return <div className="mp-external-share mp-page" ref={page}>
    <PageHeader
      pinned
      leading={<BackButton label={copy.external.backToFiles} onClick={handleBack} />}
      className="mp-share-page-header"
      title={resolved?.status === "ok" ? folder.currentTitle : copy.external.title}
      meta={copy.external.meta}
      rightSlot={resolved?.status === "ok" ? (
        <div className="mp-external-toolbar">
          <ViewToggle
            viewMode={viewMode}
            gridLabel={copy.external.viewGrid}
            listLabel={copy.external.viewList}
            onChange={setViewMode}
          />
          <IconButton label={copy.refresh} onClick={handleRefresh} disabled={pending || folder.loading}>
            <Icon name="refresh" size={16} />
          </IconButton>
          <SelectAllButton
            ids={itemIds}
            selectedIds={selected}
            onChange={setSelected}
            label={zhCN.shell.components.selectAllLabel}
          />
          {canSave ? (
            <Button variant="primary" size="sm" className="mp-external-save"
              pending={pending}
              disabled={cannotSaveNow}
              onClick={(event) => void handleSaveClick(event.currentTarget)}>{copy.external.saveToDrive}</Button>
          ) : null}
        </div>
      ) : null}
    />
    {effectiveSaveIds.length > 0 ? <SpaceShortfallHint className="mp-external-shortfall" needBytes={chosenBytes} labels={zhCN.driveSpace} /> : null}
    {!resolved && !activeError ? <LoadingState label={copy.external.loading} /> : null}
    {resolved?.status === "passcode_required" ? <form className="mp-external-passcode" onSubmit={(event) => {
      event.preventDefault(); void unlock();
    }}>
      <FormField label={copy.external.passcodeLabel} type="password" value={passcode} onChange={setPasscode} error={passcodeError} />
      <Button type="submit" variant="primary" pending={pending} disabled={!passcode || pending}>{copy.external.viewFiles}</Button>
    </form> : null}
    {resolved?.status === "unavailable" ? <EmptyState icon="alert" title={copy.external.unavailable[resolved.reason]} description={copy.external.unavailableDesc} /> : null}
    {resolved?.status === "ok" ? (
      <SharedFiles
        pageRef={page}
        breadcrumbs={folder.breadcrumbs}
        scopeKey={`${shareHandle ?? shareCode}:${folder.currentParentId ?? "root"}`}
        items={items}
        selectedIds={selected}
        viewMode={viewMode}
        loading={folder.loading}
        loadingMore={folder.loadingMore}
        nextCursor={folder.nextCursor}
        onNavigateBreadcrumb={folder.navigateTo}
        onSelectionChange={setSelected}
        onOpenEntry={handleOpenEntry}
        onLoadMore={folder.loadMore}
        onSelectAll={() => setSelected(itemIds)}
      />
    ) : null}
    {unpreviewable ? (
      <InlineNotice
        tone="info"
        message={copy.external.saveToOpenNotice}
        action={canSave ? (
          <Button
            variant="secondary"
            size="sm"
            onClick={(event) => {
              const target = unpreviewable;
              setUnpreviewable(null);
              setSelected([target.id]);
              setPicker({ origin: event.currentTarget, itemIds: [target.id], itemNames: [target.name] });
            }}
          >
            {copy.external.saveToOpenAction}
          </Button>
        ) : undefined}
      />
    ) : null}
    {foreignSave ? <InlineNotice tone="warning" message={copy.external.closedForSave} /> : null}
    {tooMany ? <InlineNotice tone="warning" message={copy.external.saveTooMany} /> : null}
    {notice.failed ? <InlineNotice tone="warning" message={notice.warning!}
      action={notice.failed.ids.length && moveEntries ? <Button variant="secondary" pending={notice.pending} disabled={notice.pending} onClick={() => void notice.retry()}>{copy.external.retryMove}</Button> : notice.failed.landing && onOpenFolder ? <Button variant="secondary" onClick={() => onOpenFolder(notice.failed!.landing!.id, notice.failed!.landing!.name)}>{copy.external.openFolder}</Button> : undefined} /> : null}
    {refusalCode ? <SpaceNotice code={refusalCode} labels={zhCN.driveSpace} fullWidth
      undone={effectiveSaveIds.length > 0 ? zhCN.driveSpace.undone.saved(effectiveSaveIds.length) : undefined} /> : null}
    {!refusalCode ? <ShareFeedback error={activeError} onReload={() => { onContentRevision(); onBack(); }} /> : null}
    {!resolved && activeError?.retry === "manual" ? <div>
      <Button variant="secondary" onClick={() => setResolveVersion((n) => n + 1)}>{copy.external.retryRead}</Button>
    </div> : null}
    {picker && listFolders ? <FolderPickerDialog open mode="copy" sourceIds={pickerIds} sessionId={sessionId}
      labels={copy.external.picker} listFolders={listFolders} originElement={picker.origin}
      onClose={() => setPicker(null)}
      onConfirm={(target) => void save(pickerIds, target.id, [], target.name, pickerNames)} /> : null}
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
