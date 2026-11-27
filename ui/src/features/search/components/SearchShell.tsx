import { createPortal } from "react-dom";
import { useLayoutEffect, useState, type ReactNode } from "react";
import { SEARCH_DISPLAY_KEY, type DrivePort, type DrivePortError } from "../../files";
import type { DriveDisplayModesController } from "../../../app/hooks/useDriveDisplayModes";
import { SearchOverlay } from "./SearchOverlay";
import { SearchResultsPage } from "./SearchResultsPage";
import { SearchToolbarField } from "./SearchToolbarField";
import { ShareCodeDialog } from "../dialogs/ShareCodeDialog";
import { useSearchWorkspace } from "../hooks/useSearchWorkspace";
import type { SearchPort, ShareResolveOutcome } from "../state/types";

interface SearchShellProps {
  activePage: string;
  sessionId: string;
  searchPort?: SearchPort;
  drivePort: DrivePort;
  shareResolve?: (input: { shareCode: string; passcode?: string | null; expectedSessionId: string }) => Promise<ShareResolveOutcome>;
  canDownload: boolean;
  onNavigate: (page: "files" | "search" | "external") => void;
  onOpenFolder: (folderId: string | null) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  onDownload?: (entries: import("../../files").DriveEntry[]) => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  now?: () => Date;
  displayModes?: DriveDisplayModesController;
  renderExternalShare?: (input: {
    code: string;
    passcode: string | null;
    token: number;
    onBack: () => void;
  }) => ReactNode;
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
  onOpenFolder,
  onOpenMedia,
  onDownload,
  onSessionChanged,
  now,
  displayModes,
  renderExternalShare,
  children,
}: SearchShellProps) {
  const [toolbarHost, setToolbarHost] = useState<HTMLElement | null>(null);
  const workspace = useSearchWorkspace({
    activePage,
    onNavigate,
    onOpenFolder,
    searchPort,
    sessionId,
    displayModes,
  });

  useLayoutEffect(() => {
    setToolbarHost(document.getElementById("mp-search-toolbar-slot"));
  }, []);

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
    />
  ) : null;

  return <>
    {toolbarHost && toolbar ? createPortal(toolbar, toolbarHost) : null}
    {children}
    {activePage === "search" && searchPort && workspace.searchQuery ? (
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
        onOpenMedia={onOpenMedia}
        onDownload={canDownload ? onDownload : undefined}
        viewMode={workspace.searchViewMode}
        onChannelViewMode={workspace.setSearchViewMode}
        viewGlobalToggle={displayModes ? {
          checked: displayModes.resolve(SEARCH_DISPLAY_KEY).viewSettingGlobal,
          onToggle: () => displayModes.toggleViewGlobal(workspace.searchViewMode),
        } : undefined}
        now={now}
        onSessionChanged={onSessionChanged}
      />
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
