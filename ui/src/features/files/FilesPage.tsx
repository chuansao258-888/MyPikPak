import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { FilterChips } from "../../components/FilterChips";
import { DriveDetails, type DetailResult } from "./DriveDetails";
import { DriveMenu } from "./DriveMenu";
import { DriveSort } from "./DriveSort";
import { NameDialog } from "./NameDialog";
import { TarPackDialog } from "./TarPackDialog";
import {
  BatchConfirmDialog,
  type BatchConfirmItem,
  BatchResultNotice,
  Button,
  ContentHeader,
  EmptyState,
  FileList,
  FolderPickerDialog,
  Icon,
  InlineNotice,
  type BreadcrumbItem,
  type CollectionEntry,
  type CollectionViewMode,
} from "../../components";
import { newRequestId } from "../../domain/id";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { toCollectionEntry } from "./format";
import { useFacetScope } from "./hooks/useFacetScope";
import {
  applyFilesFinalNames,
  beginDirectoryNavigation,
  beginLoadMore,
  beginRetryInitial,
  changeDriveQuery,
  createInitialFilesState,
  facetTitle,
  parseDriveDetail,
  parseDrivePortError,
  patchFilesEntry,
  removeFilesEntries,
  selectFilesEntry,
  setFilesViewMode,
  settleFilesRequest,
  toggleSelectAllLoaded,
} from "./reducer";
import type {
  BatchItemResult,
  DriveEntry,
  DriveFacet,
  DriveFilter,
  DrivePort,
  DrivePortError,
  DriveQueryOptions,
  FilesState,
  RequestScope,
} from "./types";
import type { TarPackInput, TarPackResult, TarTaskSnapshot } from "../../domain/cloud";

const systemNow = () => new Date();

export interface FilesPageProps {
  sessionId: string;
  drivePort: DrivePort;
  canList?: boolean;
  compactToolbar?: HTMLElement | null;
  toolbarActionsHost?: HTMLElement | null;
  now?: () => Date;
  rootResetSignal: number;
  onUpload?: (mode: "files" | "folder") => void;
  /** Bumped when another page changed the drive (e.g. trash restore); re-reads the current directory first page. */
  contentRevision?: number;
  /**
   * OQ-03/§2.7: App owns `{sessionId, confirmedIds}`. FilesPage reports the succeeded subset;
   * `toast` is true only for an all-success batch (partial batches show one persistent T3).
   */
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  /** App-owned one-shot undo used by the partial T3; App validates the stored target. */
  onUndoTrash?: () => Promise<TrashUndoResult>;
  /** Mirrors App's authoritative target so a persistent partial T3 cannot expose a stale action. */
  canUndoTrash?: boolean;
  onPublishFeedback?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  moveToTrash?: (input: {
    entryIds: string[];
    expectedSessionId: string;
    requestId: string;
  }) => Promise<BatchItemResult[]>;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onDirectoryKeyChange?: (transitionKey: string) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onOpenArchive?: (entry: { id: string; name: string }) => void;
  navigateRequest?: { token: number; path: BreadcrumbItem[] } | null;
  onNavigateConsumed?: () => void;
  tarTasks?: TarTaskSnapshot[];
  createTarPack?: (input: TarPackInput) => Promise<TarPackResult>;
  getTarStatus?: (input: { operationId: string; expectedSessionId: string }) => Promise<TarTaskSnapshot>;
  onTarStatusResolved?: (operationId: string, snapshot: TarTaskSnapshot) => void;
  onRemoveTarTask?: (operationId: string) => void;
  /** M7-D02: read-only recent/starred facet; the page loads through listFacet. */
  facet?: DriveFacet | null;
  /** Folders inside a facet always open through the all-files directory view. */
  onOpenFolderOutsideFacet?: (entry: DriveEntry) => void;
}

type BatchKind = "move" | "copy" | "trash" | "star" | "name";

export type TrashUndoResult =
  | { status: "restored"; count: number }
  | { status: "failed" | "stale" };

interface BatchPanelState {
  kind: BatchKind;
  targetFolderId: string | null;
  currentParentId: string | null;
  starred: boolean;
  results: BatchItemResult[];
  receipt: string | null;
}

interface ConfirmState {
  mode: "move" | "copy" | "trash";
  targetId: string | null;
  items: BatchConfirmItem[];
  origin: HTMLElement | null;
}

export function FilesPage({
  sessionId,
  drivePort,
  canList = true,
  compactToolbar,
  toolbarActionsHost,
  now = systemNow,
  rootResetSignal,
  onUpload,
  contentRevision = 0,
  onTrashSucceeded,
  onUndoTrash,
  canUndoTrash = false,
  onPublishFeedback,
  moveToTrash,
  reconcileTrashMutation,
  onSessionChanged,
  onDirectoryKeyChange,
  onDownload,
  onShare,
  onOpenArchive,
  navigateRequest,
  onNavigateConsumed,
  tarTasks = [], createTarPack, getTarStatus, onTarStatusResolved, onRemoveTarTask,
  facet = null,
  onOpenFolderOutsideFacet,
}: FilesPageProps) {
  const [viewState, setViewState] = useState<{
    files: FilesState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    files: createInitialFilesState(sessionId, facet),
    sessionChangedError: null,
  }));
  const state = viewState.files;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const focusAfterNavigation = useRef(false);
  const detailRequest = useRef(0);
  const [details, setDetails] = useState<{
    entryId: string; sessionId: string; epoch: number; anchor: HTMLElement; result: DetailResult | null;
  } | null>(null);
  const [context, setContext] = useState<{
    entry: CollectionEntry; sessionId: string; epoch: number; anchor: HTMLElement; x: number; y: number;
  } | null>(null);
  const [blankContext, setBlankContext] = useState<{
    sessionId: string; anchor: HTMLElement; x: number; y: number;
  } | null>(null);
  const [nameDialog, setNameDialog] = useState<{
    mode: "create" | "rename"; entryId?: string; initialValue?: string; origin: HTMLElement | null;
  } | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const nameInFlight = useRef(false);
  const [nameBusy, setNameBusy] = useState(false);
  const [nameSuggestion, setNameSuggestion] = useState<string | null>(null);
  const [tarDialog, setTarDialog] = useState<{ entryIds: string[]; originFolderId: string | null; origin: HTMLElement | null } | null>(null);
  const [tarBusy, setTarBusy] = useState(false);
  const [picker, setPicker] = useState<{ mode: "move" | "copy"; ids: string[]; origin: HTMLElement | null } | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [batch, setBatch] = useState<BatchPanelState | null>(null);
  const collectionScope = useRef({ sessionId, epoch: state.collectionEpoch });
  collectionScope.current = { sessionId, epoch: state.collectionEpoch };
  const stateRef = useRef(state);
  stateRef.current = state;

  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth <= 1120 : false,
  );

  const mountedRef = useRef(true);
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const lastExecutedScopeRef = useRef<string | null>(null);
  const lastRootResetRef = useRef<number>(rootResetSignal);
  const lastContentRevisionRef = useRef<number>(contentRevision);
  const lastSessionPropRef = useRef<string>(sessionId);
  const lastFacetPropRef = useRef<DriveFacet | null>(facet);

  const updateFiles = useCallback((updater: (prev: FilesState) => FilesState) => {
    setViewState((prev) => {
      const next = updater(prev.files);
      return next === prev.files ? prev : { ...prev, files: next };
    });
  }, []);

  const [announcement, setAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const announceSeq = useRef(0);
  // STI-14: keyed payload so identical consecutive messages still re-announce.
  const announce = useCallback((text: string) => {
    setAnnouncement({ key: ++announceSeq.current, text });
  }, []);
  const showToast = useCallback((message: string, icon: "check" | "alert" = "check", action?: { label: string; onClick: () => void }) => {
    onPublishFeedback?.(message, icon, action);
  }, [onPublishFeedback]);
  const [reconcilingTarIds, setReconcilingTarIds] = useState<Set<string>>(() => new Set());
  const [localTarOverrides, setLocalTarOverrides] = useState<Record<string, TarTaskSnapshot>>({});
  useEffect(() => {
    setReconcilingTarIds(new Set());
    setLocalTarOverrides({});
  }, [sessionId]);
  const visibleTarTasks = useMemo(
    () => tarTasks.map((task) => {
      const override = localTarOverrides[task.operationId];
      return override && override.operationId === task.operationId ? override : task;
    }),
    [tarTasks, localTarOverrides],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const mq = window.matchMedia("(max-width: 1120px)");
    const update = () => setIsCompactViewport(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    onDirectoryKeyChange?.(`${state.sessionId}:${state.parentId ?? "__root__"}`);
  }, [state.sessionId, state.parentId, onDirectoryKeyChange]);

  useEffect(() => {
    const notice = viewState.sessionChangedError;
    if (notice && notice.epoch === state.requestEpoch && state.sessionId === sessionId) {
      onSessionChangedRef.current(notice.error, state.sessionId);
    }
  }, [viewState.sessionChangedError, state.requestEpoch, state.sessionId, sessionId]);

  useEffect(() => {
    if (lastRootResetRef.current === rootResetSignal) {
      return;
    }
    lastRootResetRef.current = rootResetSignal;
    updateFiles((prev) => {
      if (prev.parentId === null) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
      });
    });
  }, [rootResetSignal]);

  useEffect(() => {
    if (lastContentRevisionRef.current === contentRevision) {
      return;
    }
    lastContentRevisionRef.current = contentRevision;
    updateFiles((prev) => beginRetryInitial(prev));
  }, [contentRevision]);

  useFacetScope({
    sessionId,
    facet,
    lastExecutedScopeRef,
    lastFacetPropRef,
    lastSessionPropRef,
    setViewState,
  });

  // Execute the active inFlight request exactly once per scope key
  useEffect(() => {
    const scope: RequestScope | null = state.inFlight;
    if (!scope || !canList || scope.sessionId !== sessionId) {
      return;
    }
    const scopeKey = `${scope.sessionId}|${scope.parentId ?? ""}|${scope.epoch}|${scope.cursor ?? ""}|${scope.kind}`;
    if (lastExecutedScopeRef.current === scopeKey) {
      return;
    }
    lastExecutedScopeRef.current = scopeKey;

    const applyOutcome = (
      outcome: { ok: true; data: unknown } | { ok: false; error: unknown },
    ) => {
      if (!mountedRef.current) {
        return;
      }
      // Functional updater prevents a same-frame stale response from overwriting a queued newer state
      setViewState((prev) => {
        const settled = settleFilesRequest(prev.files, scope, outcome);
        if (settled.state === prev.files && !settled.notifySessionChanged) {
          return prev;
        }
        return {
          files: settled.state,
          sessionChangedError:
            settled.notifySessionChanged && settled.state.error
              ? { error: settled.state.error, epoch: scope.epoch }
              : null,
        };
      });
    };

    const list = scope.facet && drivePortRef.current.listFacet
      ? drivePortRef.current.listFacet({
        facet: scope.facet,
        ...scope.query,
        cursor: scope.cursor,
        expectedSessionId: scope.sessionId,
      })
      : scope.facet
        ? Promise.reject({
            code: "unsupported_capability",
            messageKey: "ipc.unsupported_capability",
            retry: "none",
          })
        : drivePortRef.current.listDirectory({
            ...scope.query,
            parentId: scope.parentId,
            cursor: scope.cursor,
            expectedSessionId: scope.sessionId,
          });
    list.then(
      (data) => applyOutcome({ ok: true, data }),
      (error) => applyOutcome({ ok: false, error }),
    );
  }, [state.inFlight, canList, sessionId]);

  // ===== M4 write actions =====

  const applyBatchStateChange = useCallback(
    (prev: FilesState, kind: BatchKind, results: BatchItemResult[], targetFolderId: string | null, starred: boolean) => {
      const succeededIds = results
        .filter((item) => item.outcome === "succeeded")
        .map((item) => item.entryId);
      switch (kind) {
        case "name":
          return succeededIds.length > 0 ? beginRetryInitial(prev) : prev;
        case "move":
          return targetFolderId === prev.parentId
            ? applyFilesFinalNames(prev, results)
            : removeFilesEntries(prev, succeededIds);
        case "copy":
          return targetFolderId === prev.parentId && succeededIds.length > 0 ? beginRetryInitial(prev) : prev;
        case "trash":
          return removeFilesEntries(prev, succeededIds);
        case "star": {
          if (prev.facet === "starred" && !starred) {
            // M7-D02: un-starring removes the item from the starred facet at once.
            return removeFilesEntries(prev, succeededIds);
          }
          let next = prev;
          for (const id of succeededIds) {
            next = patchFilesEntry(next, id, { starred });
          }
          return next;
        }
      }
    },
    [],
  );

  const navigateToFolder = useCallback((targetId: string | null) => {
    if (targetId === null) {
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
      }));
      return;
    }
    const port = drivePortRef.current;
    if (!port.getEntry) return;
    const expected = sessionId;
    void port.getEntry({ entryId: targetId, expectedSessionId: expected }).then((detail) => {
      if (stateRef.current.sessionId !== expected) return;
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: targetId,
        breadcrumbs: [...detail.locationPath, { id: targetId, name: detail.name }],
      }));
    }, () => undefined);
  }, [sessionId, updateFiles]);

  const finishBatch = useCallback(
    (kind: BatchKind, results: BatchItemResult[], targetFolderId: string | null, currentParentId: string | null, starred: boolean, receipt: string | null) => {
      if (!mountedRef.current) return;
      const failed = results.filter((item) => item.outcome === "failed");
      const unknown = results.filter((item) => item.outcome === "unknown");
      const succeededIds = results
        .filter((item) => item.outcome === "succeeded")
        .map((item) => item.entryId);
      const succeededCount = succeededIds.length;
      const current = stateRef.current;
      if (mountedRef.current && current.parentId === currentParentId && current.sessionId === sessionId) {
        updateFiles((prev) => applyBatchStateChange(prev, kind, results, targetFolderId, starred));
      }
      if (failed.length === 0 && unknown.length === 0) {
        setBatch(null);
        if (kind === "move" || kind === "copy") {
          showToast(kind === "move" ? zhCN.files.movedToast(succeededCount) : zhCN.files.copiedToast(succeededCount),
            "check", { label: zhCN.files.viewAction, onClick: () => navigateToFolder(targetFolderId) });
        } else if (kind === "trash") {
          onTrashSucceeded?.(succeededIds, { toast: true });
        }
        // §9 T0: the ★ appears in place; screen readers get a polite announcement, no toast.
        else if (kind === "star") announce(zhCN.files.starredAnnouncement(starred, succeededCount));
      } else {
        if (kind === "trash") {
          if (succeededIds.length > 0) onTrashSucceeded?.(succeededIds, { toast: false });
        }
        setBatch({ kind, targetFolderId, currentParentId, starred, results, receipt: receipt ?? unknown.find((item) => item.operationId)?.operationId ?? null });
      }
    },
    [announce, applyBatchStateChange, navigateToFolder, onTrashSucceeded, sessionId, showToast, updateFiles],
  );

  const handleWriteError = useCallback(
    (error: unknown) => {
      const parsed = parseDrivePortError(error);
      if (parsed.code === "session_changed") {
        onSessionChangedRef.current(parsed, sessionId);
        return;
      }
      showToast(resolveMessage(parsed.messageKey), "alert");
    },
    [sessionId, showToast],
  );

  const reconcileTarTask = useCallback(
    async (operationId: string) => {
      if (!getTarStatus || reconcilingTarIds.has(operationId)) return;
      setReconcilingTarIds((previous) => new Set(previous).add(operationId));
      try {
        const snapshot = await getTarStatus({ operationId, expectedSessionId: sessionId });
        if (!mountedRef.current || snapshot.operationId !== operationId) return;
        if (onTarStatusResolved) {
          onTarStatusResolved(operationId, snapshot);
        } else {
          setLocalTarOverrides((previous) => ({ ...previous, [operationId]: snapshot }));
        }
      } catch (error) {
        if (!mountedRef.current) return;
        handleWriteError(error);
      } finally {
        if (mountedRef.current) {
          setReconcilingTarIds((previous) => {
            if (!previous.has(operationId)) return previous;
            const next = new Set(previous);
            next.delete(operationId);
            return next;
          });
        }
      }
    },
    [getTarStatus, handleWriteError, onTarStatusResolved, reconcilingTarIds, sessionId],
  );

  const runBatch = useCallback(
    (kind: BatchKind, entryIds: string[], targetFolderId: string | null, starred: boolean, previous?: BatchPanelState) => {
      const currentParentId = stateRef.current.parentId;
      const input = {
        entryIds,
        expectedSessionId: sessionId,
        requestId: newRequestId(),
      };
      const items = new Map(stateRef.current.items.map((item) => [item.id, item.name]));
      const settle = (results: BatchItemResult[]) => {
        const retained = previous?.results.filter((item) => !entryIds.includes(item.entryId)) ?? [];
        finishBatch(kind, [...retained, ...results], targetFolderId, currentParentId, starred, null);
      };
      const fail = (error: unknown) => {
        const parsed = parseDrivePortError(error);
        if (parsed.retry !== "reconcile" || !parsed.operationId) {
          handleWriteError(error);
          return;
        }
        settle(entryIds.map((entryId) => ({
          entryId, name: items.get(entryId) ?? entryId, outcome: "unknown", operationId: parsed.operationId,
        })));
      };
      if (kind === "move" && drivePort.moveEntries) {
        void drivePort.moveEntries({ ...input, targetFolderId })
          .then((outcome) => settle(outcome.results), fail);
        return;
      }
      if (kind === "copy" && drivePort.copyEntries) {
        void drivePort.copyEntries({ ...input, targetFolderId })
          .then((outcome) => settle(outcome.results), fail);
        return;
      }
      if (kind === "star" && drivePort.setStarred) {
        void drivePort.setStarred({ ...input, starred })
          .then(settle, fail);
        return;
      }
      if (kind === "trash" && moveToTrash) {
        void moveToTrash(input).then(settle, fail);
      }
    },
    [drivePort, finishBatch, handleWriteError, moveToTrash, sessionId],
  );

  const retryFailedBatch = useCallback(() => {
    if (!batch || batch.kind === "name") return;
    const failed = batch.results.filter((item) => item.outcome === "failed");
    if (failed.length === 0) return;
    runBatch(batch.kind, failed.map((item) => item.entryId), batch.targetFolderId, batch.starred, batch);
  }, [batch, runBatch]);

  const reconcile = batch?.kind === "trash" ? reconcileTrashMutation : drivePort.reconcileMutation;
  const reconcileBatch = useCallback(() => {
    if (!batch?.receipt || !reconcile) return;
    const receipt = batch.receipt;
    void reconcile({ mutationReceiptId: receipt, expectedSessionId: sessionId }).then(
      (outcome) => {
        const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
        const results = batch.results.map((item) =>
          item.operationId === receipt ? observed.get(item.entryId) ?? item : item);
        if (batch.kind === "name" && outcome.results.length) {
          finishBatch("name", outcome.results, null, batch.currentParentId, false, null);
          return;
        }
        finishBatch(batch.kind, results, batch.targetFolderId, batch.currentParentId, batch.starred, null);
      },
      (error: unknown) => {
        if (parseDrivePortError(error).code === "operation_not_found") {
          updateFiles((prev) => beginRetryInitial(prev));
          setBatch(null);
        }
        handleWriteError(error);
      },
    );
  }, [batch, reconcile, finishBatch, handleWriteError, sessionId, updateFiles]);

  const selectedEntries = useMemo(
    () => state.items.filter((item) => state.selectedIds.includes(item.id)),
    [state.items, state.selectedIds],
  );
  const allSelectedStarred = selectedEntries.length > 0 && selectedEntries.every((item) => item.starred);

  const openTrashConfirm = useCallback(() => {
    if (!moveToTrash) return;
    const ids = stateRef.current.selectedIds;
    if (ids.length === 0) return;
    const items = stateRef.current.items
      .filter((item) => ids.includes(item.id))
      .map((item) => ({ id: item.id, name: item.name, sizeBytes: item.sizeBytes }));
    if (items.length === 0) return;
    // OQ-03 (user 2026-11-24): moving to trash is undoable, so it runs at once; the T2 capsule offers 撤销.
    runBatch("trash", items.map((item) => item.id), null, false);
  }, [moveToTrash, runBatch]);

  const openPicker = useCallback(
    (mode: "move" | "copy", origin: HTMLElement | null = null) => {
      const ids = stateRef.current.selectedIds;
      if (ids.length === 0) return;
      setPicker({ mode, ids, origin });
    },
    [],
  );

  const openNameDialog = useCallback((mode: "create" | "rename", entry?: DriveEntry, origin: HTMLElement | null = null) => {
    setNameError(null);
    setNameSuggestion(null);
    setNameDialog(
      mode === "rename" && entry
        ? { mode, entryId: entry.id, initialValue: entry.name, origin }
        : { mode, origin },
    );
  }, []);

  const openTarDialog = useCallback((origin: HTMLElement | null) => {
    if (!createTarPack) return;
    const current = stateRef.current;
    const entryIds = [...current.selectedIds];
    if (entryIds.length) setTarDialog({ entryIds, originFolderId: current.parentId, origin });
  }, [createTarPack]);
  const submitTar = useCallback(async (fileName: string) => {
    const request = tarDialog;
    if (!request || !createTarPack || tarBusy) return;
    setTarBusy(true);
    try {
      await createTarPack({ ...request, fileName, expectedSessionId: sessionId, requestId: newRequestId() });
      if (mountedRef.current) setTarDialog(null);
    } catch (error) {
      handleWriteError(error);
      if (mountedRef.current) setTarDialog(null);
    } finally { if (mountedRef.current) setTarBusy(false); }
  }, [createTarPack, handleWriteError, sessionId, tarBusy, tarDialog]);

  const submitName = useCallback(async (name: string) => {
    if (!nameDialog || nameInFlight.current) return;
    const { mode, entryId } = nameDialog;
    const parentId = stateRef.current.parentId;
    const input = { expectedSessionId: sessionId, requestId: newRequestId() };
    nameInFlight.current = true;
    setNameBusy(true);
    try {
      const outcome = mode === "create"
        ? await drivePort.createFolder?.({ ...input, parentId, name })
        : entryId ? await drivePort.renameEntry?.({ ...input, entryId, newName: name }) : undefined;
      if (!outcome || !mountedRef.current) return;
      if (outcome.status === "name_conflict") {
        setNameError("该位置已存在同名条目。");
        setNameSuggestion(outcome.suggestedName);
        return;
      }
      setNameDialog(null);
      if (outcome.status === "created") {
        updateFiles((prev) => prev.parentId !== parentId ? prev : beginDirectoryNavigation(prev, {
          parentId: outcome.entry.id,
          breadcrumbs: [...prev.breadcrumbs, { id: outcome.entry.id, name: outcome.entry.name }],
        }));
        // §9 T0: the new folder appears in place; announce politely instead of a toast.
        announce(zhCN.files.folderCreatedToast);
      } else {
        updateFiles((prev) => patchFilesEntry(prev, outcome.entry.id, { name: outcome.entry.name }));
        announce(zhCN.files.renamedToast);
      }
    } catch (error) {
      const parsed = parseDrivePortError(error);
      if (parsed.retry === "reconcile" && parsed.operationId && mountedRef.current) {
        setNameDialog(null);
        finishBatch("name", [{ entryId: entryId ?? name, name, outcome: "unknown", operationId: parsed.operationId }],
          null, parentId, false, parsed.operationId);
      } else {
        handleWriteError(error);
      }
    } finally {
      nameInFlight.current = false;
      if (mountedRef.current) setNameBusy(false);
    }
  }, [announce, drivePort, finishBatch, handleWriteError, nameDialog, sessionId, updateFiles]);

  const submitConfirm = useCallback(
    (remaining: readonly BatchConfirmItem[]) => {
      const current = confirm;
      if (!current || remaining.length === 0) return;
      setConfirm(null);
      runBatch(current.mode, remaining.map((item) => item.id), current.targetId, false);
    },
    [confirm, runBatch],
  );

  const runStar = useCallback(() => {
    if (!drivePort.setStarred) return;
    const entries = selectedEntries;
    if (entries.length === 0) return;
    const nextStarred = !allSelectedStarred;
    runBatch("star", entries.map((item) => item.id), null, nextStarred);
  }, [allSelectedStarred, drivePort, runBatch, selectedEntries]);

  // ===== navigation / selection (M2) =====

  const collectionItems = useMemo(() => {
    const currentTime = now();
    return state.items.map((entry) => toCollectionEntry(entry, currentTime));
  }, [state.items, now]);

  const allSelected =
    state.items.length > 0 &&
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => state.selectedIds.includes(item.id));

  const handleNavigateCrumb = (segment: BreadcrumbItem) => {
    updateFiles((prev) => {
      const idx = prev.breadcrumbs.findIndex((b) => b.id === segment.id);
      if (idx === -1 || idx === prev.breadcrumbs.length - 1) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: segment.id,
        breadcrumbs: prev.breadcrumbs.slice(0, idx + 1),
      });
    });
  };

  const lastNavigateToken = useRef<number>(0);
  useEffect(() => {
    if (!navigateRequest || navigateRequest.token === lastNavigateToken.current) return;
    lastNavigateToken.current = navigateRequest.token;
    const target = navigateRequest.path.at(-1);
    if (target) {
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: target.id,
        breadcrumbs: navigateRequest.path,
      }));
    }
    onNavigateConsumed?.();
  }, [navigateRequest]);

  const handleOpenEntry = (entry: CollectionEntry) => {
    if (state.facet && entry.kind === "folder") {
      onOpenFolderOutsideFacet?.(state.items.find((item) => item.id === entry.id) ?? {
        id: entry.id, name: entry.name, kind: "folder", category: entry.category,
        sizeBytes: null, modifiedAt: null, starred: Boolean(entry.starred),
      });
      return;
    }
    if (entry.kind === "folder") {
      updateFiles((prev) =>
        beginDirectoryNavigation(prev, {
          parentId: entry.id,
          breadcrumbs: [...prev.breadcrumbs, { id: entry.id, name: entry.name }],
        }),
      );
      return;
    }
    onOpenArchive?.({ id: entry.id, name: entry.name });
  };

  const handleSelectEntry = (entryId: string, additive: boolean) => {
    updateFiles((prev) => selectFilesEntry(prev, entryId, additive));
  };

  const handleToggleSelectAll = () => {
    updateFiles((prev) => toggleSelectAllLoaded(prev));
  };

  const handleChangeViewMode = (mode: CollectionViewMode) => {
    updateFiles((prev) => setFilesViewMode(prev, mode));
  };

  const handleRetryInitial = () => {
    updateFiles((prev) => beginRetryInitial(prev));
  };

  const handleLoadMore = useCallback(() => {
    updateFiles((prev) => beginLoadMore(prev));
  }, [updateFiles]);

  useLayoutEffect(() => {
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroll) scroll.scrollTop = 0;
    if (focusAfterNavigation.current) {
      page.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
      focusAfterNavigation.current = false;
    }
  }, [state.collectionEpoch]);

  useEffect(() => {
    if (state.paginationStatus !== "has_more") return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    const sentinel = tail.current;
    if (!scroll || !sentinel) return;
    const check = () => {
      if (scroll.clientHeight > 0
        && sentinel.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <= scroll.clientHeight) {
        handleLoadMore();
      }
    };
    check();
    scroll.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    resize?.observe(scroll);
    if (page.current) resize?.observe(page.current);
    return () => {
      scroll.removeEventListener("scroll", check);
      resize?.disconnect();
    };
  }, [state.paginationStatus, state.items, state.viewMode, handleLoadMore]);

  const detail = details?.sessionId === sessionId && details.epoch === state.collectionEpoch ? details : null;
  const openContext = context?.sessionId === sessionId && context.epoch === state.collectionEpoch ? context : null;
  const openBlankContext = blankContext?.sessionId === sessionId ? blankContext : null;
  const requestDetails = (entryId: string, anchor: HTMLElement) => {
    if (!drivePort.getEntry) return;
    const request = ++detailRequest.current;
    const epoch = state.collectionEpoch;
    setDetails({ entryId, sessionId, anchor, epoch, result: null });
    const current = () => mountedRef.current && detailRequest.current === request
      && collectionScope.current.sessionId === sessionId && collectionScope.current.epoch === epoch;
    const fail = (error: unknown) => {
      if (!current()) return;
      const parsed = parseDrivePortError(error);
      setDetails({ entryId, sessionId, anchor, epoch, result: { error: parsed } });
      if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
    };
    void drivePort.getEntry({ entryId, expectedSessionId: sessionId }).then((output) => {
      if (!current()) return;
      const data = parseDriveDetail(output);
      if (!data || data.id !== entryId) {
        fail({ code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" });
        return;
      }
      setDetails({ entryId, sessionId, anchor, epoch, result: { data } });
    }, fail);
  };

  const closeDetails = (restoreFocus: boolean) => {
    detailRequest.current += 1;
    setDetails(null);
    if (restoreFocus) queueMicrotask(() => {
      const target = detail?.anchor.isConnected ? detail.anchor : page.current?.querySelector<HTMLElement>("h1");
      target?.focus({ preventScroll: true });
    });
  };

  const changeQuery = (query: Partial<DriveQueryOptions>) => updateFiles((prev) => changeDriveQuery(prev, query));
  const compact = isCompactViewport && compactToolbar;
  const filters: DriveFilter[] = ["all", "folder", state.parentId === null ? "video" : "file"];

  const isRoot = state.parentId === null;
  const title = state.facet
    ? facetTitle(state.facet)
    : isRoot ? zhCN.files.title : state.breadcrumbs.at(-1)?.name ?? zhCN.files.title;
  const rootSummary = state.facet
    ? undefined
    : isRoot
      ? `${zhCN.files.rootLocation} · ${zhCN.files.itemCountText(state.items.length)}`
      : undefined;

  const hasWritePort = Boolean(
    drivePort.createFolder || drivePort.renameEntry || drivePort.setStarred
    || drivePort.moveEntries || drivePort.copyEntries || moveToTrash || onShare,
  );
  const selectionBarOpen = Boolean(state.selectedIds.length > 0 && (onShare || onDownload || createTarPack || drivePort.setStarred || moveToTrash
        || (drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries))
        || (state.selectedIds.length === 1 && (drivePort.getEntry || drivePort.renameEntry))));
  const confirmTitle =
    confirm?.mode === "move" ? zhCN.files.moveTo
    : confirm?.mode === "copy" ? zhCN.files.copyTo
    : zhCN.files.moveToTrash;
  const singleContextEntry = !hasWritePort || state.selectedIds.length === 1;
  const contextItemCount =
    (openContext?.entry.kind === "folder" && singleContextEntry ? 1 : 0)
    + (drivePort.getEntry && singleContextEntry ? 1 : 0)
    + (drivePort.setStarred ? 1 : 0)
    + (drivePort.renameEntry && state.selectedIds.length === 1 ? 1 : 0)
    + (drivePort.moveEntries ? 1 : 0)
    + (drivePort.copyEntries ? 1 : 0)
    + (onShare ? 1 : 0)
    + (moveToTrash ? 1 : 0);

  return (
    <div
      ref={page}
      onKeyDown={(event) => {
        if (event.key === "Delete" && state.selectedIds.length > 0 && moveToTrash) {
          const target = event.target as HTMLElement;
          if (target.tagName === "INPUT" || target.tagName === "TEXTAREA") return;
          event.preventDefault();
          openTrashConfirm();
        }
      }}
    >
      {compact && canList ? createPortal(
        <DriveSort compact query={state.query} onChange={changeQuery}
          onCreate={drivePort.createFolder ? (origin) => openNameDialog("create", undefined, origin) : undefined}
          onUpload={onUpload} />,
        compact,
      ) : null}
      {!compact && toolbarActionsHost && drivePort.createFolder && !state.facet ? createPortal(
        <Button variant="secondary" className="mp-toolbar-action" onClick={(event) => openNameDialog("create", undefined, event.currentTarget)}>
          <Icon name="plus" size={16} />
          <span>{zhCN.files.newFolder}</span>
        </Button>,
        toolbarActionsHost,
      ) : null}
      <ContentHeader
        sortControl={!compact && canList ? <DriveSort compact={false} query={state.query} onChange={changeQuery} /> : undefined}
        breadcrumbs={state.breadcrumbs}
        rootSummary={rootSummary}
        viewMode={state.viewMode}
        selectedCount={state.selectedIds.length}
        allSelected={allSelected}
        totalLoadedCount={state.items.length}
        compactBreadcrumbs={isCompactViewport}
        labels={{
          title,
          breadcrumbNavLabel: zhCN.files.breadcrumbNavLabel,
          collapsedAncestorsLabel: zhCN.files.collapsedAncestorsLabel,
          collapsedMenuLabel: zhCN.files.collapsedMenuLabel,
          gridViewLabel: zhCN.files.gridViewLabel,
          listViewLabel: zhCN.files.listViewLabel,
          selectionCountText: zhCN.files.selectionCountText,
          toggleAllSelectionLabel: zhCN.files.toggleAllSelectionLabel,
        }}
        onNavigateCrumb={handleNavigateCrumb}
        onChangeViewMode={handleChangeViewMode}
        onToggleSelectAll={handleToggleSelectAll}
      />

      {canList ? <FilterChips ariaLabel="筛选类别">
        {filters.map((filter) => <button type="button" className="mp-filter-chip mp-press" key={filter}
          aria-pressed={state.query.filterCategory === filter} onClick={() => changeQuery({ filterCategory: filter })}>
          {zhCN.files.filter[filter]}
        </button>)}
      </FilterChips> : null}

      {!canList ? (
        <EmptyState icon="alert" title={zhCN.files.loadErrorTitle} description={resolveMessage("ipc.unsupported_capability")} />
      ) : state.loadStatus === "loading" ? (
        <EmptyState
          icon="clock"
          title={zhCN.files.loadingTitle}
          description={zhCN.files.loadingDesc}
        />
      ) : state.loadStatus === "error" ? (
        <EmptyState
          icon="alert"
          title={zhCN.files.loadErrorTitle}
          description={resolveMessage(state.error?.messageKey ?? "drive.load_failed")}
          action={
            <div style={{ display: "inline-flex", gap: 10 }}>
              {state.error?.retry === "manual" || state.error?.code === "session_changed" ? (
                <Button variant="primary" onClick={handleRetryInitial}>
                  <Icon name="retry" size={16} />
                  <span>{state.error.code === "session_changed" ? zhCN.files.reloadInitial : zhCN.files.retryLoad}</span>
                </Button>
              ) : null}
              {state.parentId !== null ? (
                <Button
                  variant="secondary"
                  onClick={() =>
                    handleNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })
                  }
                >
                  <span>{zhCN.files.backToRoot}</span>
                </Button>
              ) : null}
            </div>
          }
        />
      ) : state.loadStatus === "empty" ? (
        <EmptyState
          icon="folder"
          title={zhCN.files.emptyTitle}
          description={zhCN.files.emptyDesc}
          action={
            state.parentId !== null ? (
              <Button
                variant="secondary"
                onClick={() =>
                  handleNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })
                }
              >
                <span>{zhCN.files.backToRoot}</span>
              </Button>
            ) : undefined
          }
        />
      ) : (
        <>
          {(() => {
            const listLabels = {
              collectionAriaLabel: zhCN.files.collectionAriaLabel,
              colName: zhCN.files.colName,
              colSize: zhCN.files.colSize,
              colModified: zhCN.files.colModified,
              folderKindLabel: zhCN.folderKindLabel,
              starredLabel: zhCN.files.starredLabel,
            };
            const contextHandlers = {
              onContext: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => {
                if (!hasWritePort && (state.selectedIds.length > 1 || (!drivePort.getEntry && !onDownload && entry.kind !== "folder"))) return;
                if (hasWritePort && !state.selectedIds.includes(entry.id)) {
                  updateFiles((prev) => selectFilesEntry(prev, entry.id, false));
                }
                setContext({ entry, sessionId, anchor, x, y, epoch: state.collectionEpoch });
              },
              onBlankContext: (anchor: HTMLElement, x: number, y: number) => {
                if (!drivePort.createFolder && !canList) return;
                setBlankContext({ sessionId, anchor, x, y });
              },
            };
            return (
              <FileList
                items={collectionItems}
                selectedIds={state.selectedIds}
                viewMode={state.viewMode}
                labels={listLabels}
                onSelect={handleSelectEntry}
                onOpen={handleOpenEntry}
                onTailFocus={handleLoadMore}
                {...contextHandlers}
              />
            );
          })()}

          <div ref={tail} data-pagination-status={state.paginationStatus}>
            {state.paginationStatus === "loading_more" ? <p className="mp-loading-tail">{zhCN.files.loadingMore}</p> : null}
            {state.error && ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
              <InlineNotice
                tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                message={resolveMessage(state.error.messageKey)}
                action={state.paginationStatus === "reload_required" ? (
                  <Button variant="secondary" size="sm" onClick={handleRetryInitial}>{zhCN.files.reloadInitial}</Button>
                ) : state.paginationStatus === "append_error" && state.error.retry === "manual" ? (
                  <Button variant="secondary" size="sm" onClick={() => updateFiles((prev) => beginLoadMore(prev, true))}>
                    {zhCN.files.retryAppend}
                  </Button>
                ) : undefined}
              />
            ) : null}
          </div>
        </>
      )}
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || state.loadStatus === "empty" ? zhCN.files.loadedCount(state.items.length) : ""}
      </div>
      <div className="mp-sr-only" aria-live="polite">
        {announcement ? <span key={announcement.key}>{announcement.text}</span> : null}
      </div>
      {/* M-03 selection bar: details (M2) + M4 write actions per capability */}
      <div className="mp-selection-bar mp-glass" data-open={selectionBarOpen}
        aria-hidden={!selectionBarOpen} inert={!selectionBarOpen}>
          {/* Demo: DEC-047 groups — share | star, details | download, move, copy, rename | trash */}
          {onShare ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.share}
              title={zhCN.files.share} onClick={(event) => onShare(selectedEntries, event.currentTarget)}>
              <Icon name="share" />
            </Button>
          ) : null}
          {Boolean(onShare) && ((Boolean(drivePort.setStarred) || (Boolean(drivePort.getEntry) && state.selectedIds.length === 1)) || (Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && state.selectedIds.length === 1)) || Boolean(moveToTrash)) ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
          {drivePort.setStarred ? (
            <Button className="mp-detail-action" variant="secondary"
              aria-label={allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
              title={allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
              onClick={runStar}>
              <Icon name="star" />
            </Button>
          ) : null}
          {drivePort.getEntry && state.selectedIds.length === 1 ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.details}
              title={zhCN.files.details} onClick={(event) => requestDetails(state.selectedIds[0]!, event.currentTarget)}>
              <Icon name="doc" />
            </Button>
          ) : null}
          {(Boolean(drivePort.setStarred) || (Boolean(drivePort.getEntry) && state.selectedIds.length === 1)) && ((Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && state.selectedIds.length === 1)) || Boolean(moveToTrash)) ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
          {onDownload ? (
            <Button className="mp-detail-action mp-download-action" variant="secondary" aria-label={zhCN.files.download}
              title={zhCN.files.download}
              onClick={() => onDownload(state.items.filter((item) => state.selectedIds.includes(item.id)))}>
              <Icon name="download" />
            </Button>
          ) : null}
          {createTarPack ? <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.tarPack}
            title={zhCN.files.tarPack} onClick={(event) => openTarDialog(event.currentTarget)}><Icon name="archive" /></Button> : null}
          {drivePort.listFolders && drivePort.moveEntries ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.moveTo}
              title={zhCN.files.moveTo} onClick={(event) => openPicker("move", event.currentTarget)}>
              <Icon name="move" />
            </Button>
          ) : null}
          {drivePort.listFolders && drivePort.copyEntries ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.copyTo}
              title={zhCN.files.copyTo} onClick={(event) => openPicker("copy", event.currentTarget)}>
              <Icon name="copy" />
            </Button>
          ) : null}
          {drivePort.renameEntry && state.selectedIds.length === 1 ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.rename}
              title={zhCN.files.rename} onClick={(event) => openNameDialog("rename", selectedEntries[0], event.currentTarget)}>
              <Icon name="pencil" />
            </Button>
          ) : null}
          {(Boolean(onDownload) || Boolean(drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) || (Boolean(drivePort.renameEntry) && state.selectedIds.length === 1)) && Boolean(moveToTrash) ? <span className="mp-sel-sep" aria-hidden="true" /> : null}
          {moveToTrash ? (
            <Button className="mp-detail-action mp-detail-action--danger" variant="secondary" aria-label={zhCN.files.moveToTrash}
              title={zhCN.files.moveToTrash} onClick={openTrashConfirm}>
              <Icon name="trash" />
            </Button>
          ) : null}
      </div>
      {visibleTarTasks.length > 0 ? <section className="mp-cloud-pending mp-glass-panel mp-tar-tasks" aria-label={zhCN.files.tarTaskTitle}>
        <header><h2>{zhCN.files.tarTaskTitle}</h2></header><ul>
          {visibleTarTasks.map((task) => <li key={task.operationId} className="mp-cloud-pending-row" data-state={task.state}>
            <span className="mp-cloud-pending-name">{task.fileName ?? zhCN.files.tarTaskFallback}</span>
            <small>{task.state === "confirmed" ? zhCN.files.tarCompleted : task.state === "failed" ? zhCN.files.tarFailed : task.state === "outcome_unknown" ? zhCN.files.tarUnknown : zhCN.files.tarRunning}</small>
            {(task.state === "pending" || task.state === "running") ? <span className="mp-progress mp-progress--indeterminate" role="progressbar" aria-label={zhCN.files.tarRunning}><span className="mp-progress-fill" /></span> : null}
            {task.state === "outcome_unknown" && getTarStatus ? <Button size="sm" variant="secondary" disabled={reconcilingTarIds.has(task.operationId)} onClick={() => { void reconcileTarTask(task.operationId); }}>{zhCN.files.reconcileLabel}</Button> : null}
            {(task.state === "failed" || task.state === "outcome_unknown") && onRemoveTarTask ? <Button size="sm" variant="secondary" onClick={() => onRemoveTarTask(task.operationId)}>{zhCN.files.removeItemLabel}</Button> : null}
          </li>)}
        </ul>
      </section> : null}
      {openContext ? (
        <DriveMenu className="mp-context-menu" label="条目操作" anchor={openContext.anchor}
          position={{
            left: Math.min(openContext.x, window.innerWidth - 223),
            top: Math.min(openContext.y, window.innerHeight - ((contextItemCount + (onDownload ? 1 : 0)) * 34 + 20)),
          }}
          onClose={(restore) => {
            if (restore) openContext.anchor.focus({ preventScroll: true });
            setContext(null);
          }}>
          {openContext.entry.kind === "folder" && singleContextEntry ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              focusAfterNavigation.current = true;
              handleOpenEntry(openContext.entry);
            }}>打开</button>
          ) : null}
          {drivePort.getEntry && singleContextEntry ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              requestDetails(openContext.entry.id, openContext.anchor);
            }}><Icon name="doc" size={16} />{zhCN.files.details}</button>
          ) : null}
          {onShare ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              const target = state.items.find((entry) => entry.id === openContext.entry.id);
              if (target) onShare(selectedEntries.some((entry) => entry.id === target.id) ? selectedEntries : [target], openContext.anchor);
            }}><Icon name="share" size={16} />{zhCN.files.share}</button>
          ) : null}
          {drivePort.setStarred ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              runStar();
            }}><Icon name="star" size={16} />{allSelectedStarred ? zhCN.files.unstar : zhCN.files.star}</button>
          ) : null}
          {drivePort.renameEntry && state.selectedIds.length === 1 ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              openNameDialog("rename", selectedEntries[0], openContext.anchor);
            }}><Icon name="pencil" size={16} />{zhCN.files.rename}</button>
          ) : null}
          {drivePort.listFolders && drivePort.moveEntries ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              openPicker("move", openContext.anchor);
            }}><Icon name="move" size={16} />{zhCN.files.moveTo}</button>
          ) : null}
          {drivePort.listFolders && drivePort.copyEntries ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              openPicker("copy", openContext.anchor);
            }}><Icon name="copy" size={16} />{zhCN.files.copyTo}</button>
          ) : null}
          {moveToTrash ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              openTrashConfirm();
            }}><Icon name="trash" size={16} />{zhCN.files.moveToTrash}</button>
          ) : null}
          {onDownload ? (
            <button type="button" role="menuitem" onClick={() => {
              const entry = state.items.find((item) => item.id === openContext.entry.id);
              openContext.anchor.focus({ preventScroll: true });
              setContext(null);
              if (entry) onDownload([entry]);
            }}>{zhCN.files.download}</button>
          ) : null}
        </DriveMenu>
      ) : null}

      {openBlankContext ? (
        <DriveMenu className="mp-context-menu" label="空白处操作" anchor={openBlankContext.anchor}
          position={{
            left: Math.min(openBlankContext.x, window.innerWidth - 223),
            top: Math.min(openBlankContext.y, window.innerHeight - 100),
          }}
          onClose={(restore) => {
            if (restore) openBlankContext.anchor.focus({ preventScroll: true });
            setBlankContext(null);
          }}>
          {drivePort.createFolder ? (
            <button type="button" role="menuitem" onClick={() => {
              setBlankContext(null);
              openNameDialog("create", undefined, openBlankContext.anchor);
            }}><Icon name="plus" size={16} />{zhCN.files.newFolder}</button>
          ) : null}
          <button type="button" role="menuitem" onClick={() => {
            setBlankContext(null);
            handleRetryInitial();
          }}><Icon name="refresh" size={16} />{zhCN.files.refreshLabel}</button>
        </DriveMenu>
      ) : null}

      {detail ? (
        <DriveDetails result={detail.result} now={now} close={() => closeDetails(true)}
          retry={() => requestDetails(detail.entryId, detail.anchor)}
          navigate={(path) => {
            closeDetails(false);
            focusAfterNavigation.current = true;
            updateFiles((prev) => beginDirectoryNavigation(prev, { parentId: path.at(-1)!.id, breadcrumbs: path }));
          }} />
      ) : null}

      {/* M4 dialogs */}
      <NameDialog
        open={nameDialog !== null}
        mode={nameDialog?.mode ?? "create"}
        initialValue={nameDialog?.initialValue ?? ""}
        errorText={nameError}
        suggestion={nameSuggestion}
        busy={nameBusy}
        originElement={nameDialog?.origin ?? null}
        onClose={() => setNameDialog(null)}
        onSubmit={submitName}
      />
      <TarPackDialog open={tarDialog !== null} busy={tarBusy} originElement={tarDialog?.origin ?? null}
        onClose={() => setTarDialog(null)} onSubmit={submitTar} />

      {drivePort.listFolders ? (
        <FolderPickerDialog
          open={picker !== null}
          mode={picker?.mode ?? "move"}
          sourceIds={picker?.ids ?? []}
          sessionId={sessionId}
          originElement={picker?.origin ?? null}
          labels={{
            title: (picker?.mode ?? "move") === "move" ? zhCN.files.moveTo : zhCN.files.copyTo,
            rootLabel: zhCN.files.rootAncestor,
            backLabel: zhCN.files.pickerBackLabel,
            currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
            loadingLabel: zhCN.files.pickerLoadingLabel,
            emptyLabel: zhCN.files.pickerEmptyLabel,
            retryLabel: zhCN.files.pickerRetryLabel,
            reloadLabel: zhCN.files.pickerReloadLabel,
            confirmLabel:
              (picker?.mode ?? "move") === "move"
                ? zhCN.files.pickerConfirmMoveLabel
                : zhCN.files.pickerConfirmCopyLabel,
            cancelLabel: zhCN.files.cancelLabel,
          }}
          listFolders={(input) => drivePort.listFolders!(input)}
          resolveError={(error) => {
            const parsed = parseDrivePortError(error);
            if (parsed.code === "session_changed") {
              onSessionChangedRef.current(parsed, sessionId);
              return null;
            }
            return parsed.retry === "none" ? { retry: "none" } : { retry: "manual" };
          }}
          onClose={() => setPicker(null)}
          onConfirm={(target) => {
            const current = picker;
            if (!current) return;
            const ids = current.ids;
            const items = stateRef.current.items
              .filter((item) => ids.includes(item.id))
              .map((item) => ({ id: item.id, name: item.name, sizeBytes: item.sizeBytes }));
            setPicker(null);
            setConfirm({ mode: current.mode, targetId: target.id, items, origin: current.origin });
          }}
        />
      ) : null}

      <BatchConfirmDialog
        open={confirm !== null}
        title={confirmTitle}
        cancelLabel={zhCN.files.cancelLabel}
        confirmLabel={confirmTitle}
        removeLabel={zhCN.files.removeItemLabel}
        countText={confirm?.mode === "trash" ? zhCN.files.trashConfirmCountText : zhCN.files.batchCountText}
        sizeUnknownText={zhCN.files.sizeUnknownText}
        items={confirm?.items ?? []}
        danger={confirm?.mode === "trash"}
        originElement={confirm?.origin ?? null}
        onClose={() => setConfirm(null)}
        onConfirm={submitConfirm}
      />

      {batch ? (
        <BatchResultNotice
          results={batch.results.map((item) => ({
            entryId: item.entryId,
            name: item.name,
            outcome: item.outcome,
            code: item.code ?? null,
          }))}
          groupSucceededLabel={zhCN.files.batchSucceededLabel}
          groupFailedLabel={zhCN.files.batchFailedLabel}
          groupUnknownLabel={zhCN.files.batchUnknownLabel}
          retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel}
          closeLabel={zhCN.files.closeLabel}
          action={batch.kind === "trash" && batch.results.some((item) => item.outcome === "succeeded") && onUndoTrash && canUndoTrash ? {
            label: zhCN.files.undoTrashedAction,
            onClick: () => {
              // Keep failed/unknown rows and their retry/reconcile actions.
              void onUndoTrash().then((outcome) => {
                if (outcome.status === "restored" || outcome.status === "stale") {
                  // A new T2 may have atomically consumed App's target while this persistent T3 stayed mounted.
                  // Keep unresolved rows, but never leave a stale restore action behind.
                  setBatch((current) => current ? {
                    ...current,
                    results: current.results.filter((item) => item.outcome !== "succeeded"),
                  } : current);
                }
              });
            },
          } : null}
          onRetryFailed={batch.kind === "name" ? undefined : retryFailedBatch}
          onReconcile={batch.receipt && reconcile ? reconcileBatch : undefined}
          onClose={() => setBatch(null)}
        />
      ) : null}

    </div>
  );
}
