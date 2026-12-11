import { createSidebarNavItems, type AppRoute } from "../routes";
import { startTransition } from "react";
import { flushSync } from "react-dom";
import { isPageModuleResolved } from "../WorkspacePages/pageLoads";

export function useAppSidebarNavigation({
  activePage,
  setActivePage,
  setFilesSearchOrigin,
  clearSearchForSidebarNavigation,
  filesNav,
  canListFacet,
  hasTransfers,
  transferBadge,
  showTrash,
  canListShares,
  hasHistory,
  hasCollections,
  hasPins,
  onTransfers,
  onTrash,
}: {
  activePage: AppRoute;
  setActivePage: (page: AppRoute) => void;
  setFilesSearchOrigin: (origin: { folderId: string | null } | null) => void;
  clearSearchForSidebarNavigation: () => void;
  filesNav: { handleFilesNav: () => void; handleFacetNav: (page: "recent" | "starred") => void };
  canListFacet: boolean;
  hasTransfers: boolean;
  transferBadge: number;
  showTrash: boolean;
  canListShares: boolean;
  hasHistory: boolean;
  hasCollections: boolean;
  hasPins: boolean;
  onTransfers: () => void;
  onTrash: () => void;
}) {
  return createSidebarNavItems({
    activePage,
    canListFacet,
    hasTransfers,
    transferBadge,
    showTrash,
    canListShares,
    hasHistory,
    hasCollections,
    hasPins,
    onFiles: () => { clearSearchForSidebarNavigation(); setFilesSearchOrigin(null); filesNav.handleFilesNav(); },
    onTransfers: () => { clearSearchForSidebarNavigation(); setFilesSearchOrigin(null); onTransfers(); },
    onTrash: () => { clearSearchForSidebarNavigation(); setFilesSearchOrigin(null); onTrash(); },
    onNavigate: (page) => {
      clearSearchForSidebarNavigation();
      if (page === "recent" || page === "starred") {
        setFilesSearchOrigin(null);
        filesNav.handleFacetNav(page);
        return;
      }
      setFilesSearchOrigin(null);
      if (page !== "pinned" && isPageModuleResolved(page)) {
        flushSync(() => setActivePage(page));
      } else {
        startTransition(() => setActivePage(page));
      }
    },
  });
}
