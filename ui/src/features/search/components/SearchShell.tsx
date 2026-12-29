import { createPortal } from "react-dom";
import { useEffect, useLayoutEffect, useState, type ReactNode } from "react";
import { type DriveDisplayModesController, type DrivePort, type DrivePortError } from "../../files";
import { shareCodeFromMatchedUrl } from "../../../domain/clipboard";
import { OPEN_EXTERNAL_SHARE_EVENT } from "../../../domain/shareView";
import { SEARCH_OVERLAY_ID, SearchOverlay } from "./SearchOverlay";
import { SearchResultsPage } from "./SearchResultsPage";
import { SearchToolbarField } from "./SearchToolbarField";
import { ShareCodeDialog } from "../dialogs/ShareCodeDialog";
import { useSearchWorkspace, type SearchNavigationTarget } from "../hooks/useSearchWorkspace";
import type { SearchPort, ShareResolveOutcome } from "../state/types";
import type { BatchRenameOpenRequest } from "../../../domain/batchRename";
import type { CollectionEntry, CollectionMembershipBadge } from "../../../components";

interface SearchShellProps {
  activePage: string;
  sessionId: string;
  searchPort?: SearchPort;
  drivePort: DrivePort;
  shareResolve?: (input: { shareCode: string; passcode?: string | null; expectedSessionId: string }) => Promise<ShareResolveOutcome>;
  canDownload: boolean;
  onNavigate: (page: SearchNavigationTarget) => void;
  onClearSearch?: () => void;
  onRegisterSidebarSearchClear?: (clear: () => void) => void;
  onOpenFolder: (folderId: string | null, folderName?: string | null) => void;
  onOpenLocation?: (hit: import("../state/types").SearchHit) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  onDownload?: (entries: import("../../files").DriveEntry[]) => void;
  onSetWallpaper?: (entryId: string) => void;
  onShare?: (entries: import("../../files").DriveEntry[], origin: HTMLElement | null) => void;
  /** COL-R09: App-owned collections picker shared with the Files page. */
  onAddToCollections?: (entryIds: string[]) => void;
  recentCollections?: import("../../../components").RecentCollection[];
  onQuickAddToCollection?: (entryIds: string[], collectionId: string) => void;
  collectionMemberships?: ReadonlyMap<string, CollectionMembershipBadge>;
  onVisibleCollectionEntriesChange?: (entries: readonly CollectionEntry[]) => void;
  moveToTrash?: import("../../files").FilesPageProps["moveToTrash"];
  onTrashSucceeded?: import("../../files").FilesPageProps["onTrashSucceeded"];
  onUndoTrash?: import("../../files").FilesPageProps["onUndoTrash"];
  canUndoTrash?: boolean;
  reconcileTrashMutation?: import("../../files").FilesPageProps["reconcileTrashMutation"];
  onPublishFeedback?: import("../../files").FilesPageProps["onPublishFeedback"];
  onContentRevision?: () => void;
  /** BRN-01: App-owned batch rename entry shared with the Files page. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
  /** CONS-R11 (SEL-A04): the App-owned pin controller, the same instance FilesPage gets. */
  localPins?: import("./SearchResultsPage/types").SearchResultsPageProps["localPins"];
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  now?: () => Date;
  displayModes?: DriveDisplayModesController;
  renderExternalShare?: (input: {
    code: string;
    passcode: string | null;
    token: number;
    onBack: () => void;
  }) => ReactNode;
  onExternalShareChange?: (open: boolean) => void;
  /** CLIP-1b: a new object opens 查看分享码 prefilled (转存 from the clipboard bar). */
  clipboardSharePrefill?: { code: string; passcode: string | null } | null;
  children?: ReactNode;
}

/** Owns M7a search state and renders each search surface through the app slots. */
export function SearchShell({
  activePage,
  sessionId,
  searchPort,
  drivePort,
  shareResolve,
  canDownload,
  onNavigate,
  onClearSearch,
  onRegisterSidebarSearchClear,
  onOpenFolder,
  onOpenLocation,
  onOpenMedia,
  onDownload,
  onSetWallpaper,
  onShare,
  onAddToCollections,
  recentCollections,
  onQuickAddToCollection,
  collectionMemberships,
  onVisibleCollectionEntriesChange,
  moveToTrash,
  onTrashSucceeded,
  onUndoTrash,
  canUndoTrash,
  reconcileTrashMutation,
  onPublishFeedback,
  onContentRevision,
  onBatchRename,
  localPins,
  onSessionChanged,
  now,
  displayModes,
  renderExternalShare,
  onExternalShareChange,
  clipboardSharePrefill,
  children,
}: SearchShellProps) {
  const [toolbarHost, setToolbarHost] = useState<HTMLElement | null>(null);
  const workspace = useSearchWorkspace({
    activePage,
    onNavigate,
    onClearSearch,
    onOpenFolder,
    searchPort,
    sessionId,
    displayModes,
  });

  useEffect(() => {
    onRegisterSidebarSearchClear?.(workspace.clearSearchForSidebarNavigation);
  }, [onRegisterSidebarSearchClear, workspace.clearSearchForSidebarNavigation]);

  const hasExternalShare = workspace.externalShare !== null;
  useEffect(() => {
    onExternalShareChange?.(hasExternalShare);
  }, [hasExternalShare, onExternalShareChange]);

  // SHR-UI-R2: the share detail's 查看分享文件 link enters the existing ExternalSharePage resolve flow.
  useEffect(() => {
    const openExternalShare = (event: Event) => {
      if (!shareResolve) return;
      const shareUrl = (event as CustomEvent<{ shareUrl?: string }>).detail?.shareUrl;
      const code = shareUrl ? shareCodeFromMatchedUrl(shareUrl) : null;
      if (code) workspace.acceptShareCode(code, null);
    };
    window.addEventListener(OPEN_EXTERNAL_SHARE_EVENT, openExternalShare);
    return () => window.removeEventListener(OPEN_EXTERNAL_SHARE_EVENT, openExternalShare);
  }, [shareResolve, workspace.acceptShareCode]);

  useLayoutEffect(() => {
    setToolbarHost(document.getElementById("mp-search-toolbar-slot"));
  }, []);

  useEffect(() => {
    if (!shareResolve || !clipboardSharePrefill) return;
    workspace.setShareCodeDialog({ origin: null, prefill: clipboardSharePrefill });
  }, [clipboardSharePrefill]);

  const toolbar = searchPort ? (
    <SearchToolbarField
      value={workspace.searchDraft}
      active={workspace.overlayOpen}
      inputRef={workspace.searchFieldRef}
      onChange={workspace.setSearchDraft}
      onActivate={() => {
        workspace.setOverlayOpen(true);
        workspace.refreshHistory();
        workspace.refreshIndexStatus();
      }}
      onSubmit={(keyword) => workspace.submitSearch(keyword, workspace.searchFilter)}
      onClear={workspace.clearSearchDraft}
      onEscape={() => workspace.setOverlayOpen(false)}
      onArrowDown={() => {
        const firstRow = document.querySelector<HTMLElement>(`#${SEARCH_OVERLAY_ID} .mp-search-history-keyword`);
        (firstRow ?? document.getElementById(SEARCH_OVERLAY_ID))?.focus();
      }}
    />
  ) : null;

  return <>
    {toolbarHost && toolbar ? createPortal(toolbar, toolbarHost) : null}
    {children}
    {/* R59-E N2 (SRC-B05): the results page stays mounted (hidden like the
        Files keep-alive box) while a folder opened from it is on screen. */}
    {searchPort && workspace.searchQuery ? (
      <div className="mp-search-keepalive" style={{ display: activePage === "search" ? undefined : "none" }} aria-hidden={activePage !== "search" || undefined} inert={activePage !== "search"}>
        <SearchResultsPage
          key={`${sessionId}:search`}
          sessionId={sessionId}
          port={searchPort}
          drivePort={drivePort}
          query={workspace.searchQuery}
          indexStatus={workspace.indexStatus}
          onRebuild={workspace.runSearchRebuild}
          onCancelRebuild={workspace.runSearchCancelRebuild}
          onFilterChange={workspace.changeSearchFilter}
          onOpenFolder={workspace.openSearchFolder}
          onOpenLocation={onOpenLocation}
          onOpenMedia={onOpenMedia}
          onDownload={canDownload ? onDownload : undefined}
          onSetWallpaper={onSetWallpaper}
          onShare={onShare}
          onAddToCollections={onAddToCollections}
          recentCollections={recentCollections}
          onQuickAddToCollection={onQuickAddToCollection}
          collectionMemberships={collectionMemberships}
          onVisibleCollectionEntriesChange={onVisibleCollectionEntriesChange}
          moveToTrash={moveToTrash}
          onTrashSucceeded={onTrashSucceeded}
          onUndoTrash={onUndoTrash}
          canUndoTrash={canUndoTrash}
          reconcileTrashMutation={reconcileTrashMutation}
          onPublishFeedback={onPublishFeedback}
          onContentRevision={onContentRevision}
          onOpenFolderById={onOpenFolder}
          onBack={workspace.clearSearchDraft}
          active={activePage === "search"}
          sort={workspace.searchSort}
          onChangeSort={workspace.changeSearchSort}
          viewMode={workspace.searchViewMode}
          onChannelViewMode={workspace.setSearchViewMode}
          now={now}
          onSessionChanged={onSessionChanged}
          onBatchRename={onBatchRename}
          localPins={localPins}
        />
      </div>
    ) : null}
    {workspace.overlayOpen && searchPort ? (
      <SearchOverlay
        anchor={workspace.searchFieldRef.current?.parentElement ?? null}
        history={workspace.searchHistory}
        supportedFilters={workspace.indexStatus?.supportedFilters ?? []}
        activeFilter={workspace.searchFilter}
        onFilterChange={workspace.changeSearchFilter}
        onSubmit={(keyword) => workspace.submitSearch(keyword, workspace.searchFilter)}
        onRemoveHistory={workspace.runSearchHistoryRemove}
        onClearHistory={workspace.runSearchHistoryClear}
        onOpenShareCode={shareResolve ? workspace.openShareCode : undefined}
        onClose={() => workspace.setOverlayOpen(false)}
      />
    ) : null}
    {shareResolve ? (
      <ShareCodeDialog
        open={workspace.shareCodeDialog !== null}
        sessionId={sessionId}
        resolve={shareResolve}
        originElement={workspace.shareCodeDialog?.origin ?? null}
        prefill={workspace.shareCodeDialog?.prefill ?? null}
        onClose={() => workspace.setShareCodeDialog(null)}
        onValid={workspace.acceptShareCode}
        onSessionChanged={onSessionChanged}
      />
    ) : null}
    {activePage === "external" && workspace.externalShare && renderExternalShare
      ? renderExternalShare({ ...workspace.externalShare, onBack: workspace.closeExternalShare })
      : null}
  </>;
}
