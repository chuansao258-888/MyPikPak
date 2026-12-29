import { SelectionBar, BatchDialogs, DriveDetails, NameDialog, createSelectionActionGroups, type DetailResult, type DriveEntry } from "../../../files";
import type { BreadcrumbItem } from "../../../../components";
import type { SearchHit, SearchPageState } from "../../state/types";
import type { useSearchContextMenu } from "../../hooks/useSearchContextMenu";
import type { useSearchSelectionActions } from "../../hooks/useSearchSelectionActions";
import { SearchContextMenu } from "../SearchContextMenu";
import type { SearchResultsPageProps } from "./types";

type SelectionActions = ReturnType<typeof useSearchSelectionActions>;
type ContextMenu = ReturnType<typeof useSearchContextMenu>;

interface SearchResultsOverlaysProps extends Pick<SearchResultsPageProps,
  | "sessionId" | "drivePort" | "canUndoTrash" | "onUndoTrash" | "onSessionChanged"
  | "onAddToCollections" | "recentCollections" | "onQuickAddToCollection" | "onShare" | "onDownload" | "onSetWallpaper"
  | "moveToTrash" | "onOpenFolder" | "onOpenLocation" | "onOpenMedia"
> {
  state: SearchPageState;
  selectedEntries: DriveEntry[];
  allSelectedStarred: boolean;
  selectionBarOpen: boolean;
  selection: SelectionActions;
  openBatchRename?: () => void;
  openDetails(entryId: string, anchor: HTMLElement): void;
  onAddToCollectionsSelected?: () => void;
  onOpenTarDialog(): void;
  /** CONS-R11 (SEL-A04): shared pin controller + the page's grouped toggle. */
  localPins?: SearchResultsPageProps["localPins"];
  onTogglePins(ids: string[]): void;
  contextMenu: ContextMenu;
  contextHit: SearchHit | null;
  details: { entryId: string; anchor: HTMLElement; epoch: number; result: DetailResult | null; initialEntry: DriveEntry | null } | null;
  thumbnailUrls: ReadonlyMap<string, string>;
  closeDetails(): void;
  retryDetails(): void;
  navigateDetails(path: BreadcrumbItem[]): void;
}

export function SearchResultsOverlays({
  sessionId,
  drivePort,
  canUndoTrash = false,
  onUndoTrash,
  onSessionChanged,
  onAddToCollections,
  recentCollections,
  onQuickAddToCollection,
  onShare,
  onDownload,
  onSetWallpaper,
  moveToTrash,
  onOpenFolder,
  onOpenLocation,
  onOpenMedia,
  state,
  selectedEntries,
  allSelectedStarred,
  selectionBarOpen,
  selection,
  openBatchRename,
  openDetails,
  onAddToCollectionsSelected,
  onOpenTarDialog,
  localPins,
  onTogglePins,
  contextMenu,
  contextHit,
  details,
  thumbnailUrls,
  closeDetails,
  retryDetails,
  navigateDetails,
}: SearchResultsOverlaysProps) {
  // CONS-R11 (SEL-A04): the bar gains 固定/取消固定 exactly like FilesPage (FilesPage.tsx:345),
  // which createSelectionActionGroups renders in the same name/order/position.
  const selectionBarProps = {
    open: selectionBarOpen || Boolean(localPins && selectedEntries.length > 0),
    onAddToCollections: onAddToCollectionsSelected, drivePort,
    selectedIds: state.selectedIds, selectedEntries, items: state.items, allSelectedStarred,
    allSelectedPinned: state.selectedIds.length > 0 && state.selectedIds.every((id) => localPins?.pinnedIds.has(id)),
    onTogglePin: localPins ? () => onTogglePins(state.selectedIds) : undefined,
    hasMoveToTrash: Boolean(moveToTrash), hasCreateTarPack: false,
    onShare, onRunStar: selection.batchOps.runStar, onRequestDetails: openDetails,
    onDownload, onSetWallpaper, onOpenTarDialog, onOpenPicker: selection.batchOps.openPicker,
    onOpenRename: (entry: DriveEntry | undefined, origin: HTMLElement | null) => selection.nameDlg.openNameDialog("rename", entry, origin),
    onBatchRename: openBatchRename, onOpenTrashConfirm: selection.batchOps.openTrashConfirm,
  };
  const selectionActionGroups = createSelectionActionGroups(selectionBarProps);
  return (
    <>
      <SelectionBar {...selectionBarProps} actionGroups={selectionActionGroups} />
      <div className="mp-sr-only" aria-live="polite">
        {selection.announcement ? <span key={selection.announcement.key}>{selection.announcement.text}</span> : null}
      </div>
      <NameDialog
        open={selection.nameDlg.nameDialog !== null} mode={selection.nameDlg.nameDialog?.mode ?? "create"}
        initialValue={selection.nameDlg.nameDialog?.initialValue ?? ""}
        draftValue={selection.nameDlg.nameDialog?.draftValue}
        errorText={selection.nameDlg.nameError}
        suggestion={selection.nameDlg.nameSuggestion} blocked={selection.nameDlg.nameBlocked}
        onDraftChange={selection.nameDlg.reportNameDraft}
        originElement={selection.nameDlg.nameDialog?.origin ?? null}
        onClose={() => selection.nameDlg.setNameDialog(null)} onSubmit={selection.nameDlg.submitName}
      />
      <BatchDialogs
        sessionId={sessionId} drivePort={drivePort} picker={selection.batchOps.picker}
        confirm={selection.batchOps.confirm} batch={selection.batchOps.batch}
        canUndoTrash={canUndoTrash} hasUndoTrash={Boolean(onUndoTrash)} canReconcile={selection.batchOps.canReconcile}
        onSessionChanged={onSessionChanged} onClosePicker={() => selection.batchOps.setPicker(null)}
        onConfirmPicker={selection.batchOps.confirmPicker} onCloseConfirm={() => selection.batchOps.setConfirm(null)}
        onSubmitConfirm={selection.batchOps.submitConfirm} onUndoTrash={selection.batchOps.handleUndoBatchTrash}
        onRetryFailedBatch={selection.batchOps.retryFailedBatch} onReconcileBatch={selection.batchOps.reconcileBatch}
        reconciling={selection.batchOps.reconciling} onCloseBatchStart={selection.batchOps.cancelReconcile}
        onCloseBatch={selection.batchOps.closeBatch}
      />
      {contextMenu.openContext && contextHit ? (
        <SearchContextMenu
          target={contextMenu.openContext} hit={contextHit}
          drivePort={drivePort} selectedIds={state.selectedIds} selectedEntries={selectedEntries}
          allSelectedStarred={allSelectedStarred}
          localPins={localPins} onTogglePins={onTogglePins}
          onAddToCollections={onAddToCollections} recentCollections={recentCollections} onQuickAddToCollection={onQuickAddToCollection} onShare={onShare} onDownload={onDownload} moveToTrash={moveToTrash}
          onOpenFolder={onOpenFolder} onOpenLocation={onOpenLocation} onOpenMedia={onOpenMedia}
          onDetails={openDetails} onStar={selection.batchOps.runStar}
          onRename={(entry, origin) => selection.nameDlg.openNameDialog("rename", entry, origin)}
          onBatchRename={openBatchRename}
          onPicker={(mode, origin) => selection.batchOps.openPicker(mode, origin)}
          onTrash={selection.batchOps.openTrashConfirm}
          selectionActionGroups={selectionActionGroups}
          onDismiss={contextMenu.dismissContext} onClose={contextMenu.closeContext}
        />
      ) : null}
      {details ? (
        <DriveDetails
          result={details.result}
          initialEntry={details.initialEntry}
          thumbnailUrl={details.initialEntry?.kind === "file" ? thumbnailUrls.get(details.entryId) ?? null : null}
          close={closeDetails}
          retry={retryDetails}
          navigate={navigateDetails}
        />
      ) : null}
    </>
  );
}
