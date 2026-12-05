import { createSidebarNavItems, type AppRoute } from "../routes";

export function useAppSidebarNavigation({
  activePage,
  setActivePage,
  setFilesSearchOrigin,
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
    onFiles: () => { setFilesSearchOrigin(null); filesNav.handleFilesNav(); },
    onTransfers,
    onTrash,
    onNavigate: (page) => {
      if (page === "recent" || page === "starred") {
        setFilesSearchOrigin(null);
        filesNav.handleFacetNav(page);
        return;
      }
      setFilesSearchOrigin(null);
      setActivePage(page);
    },
  });
}
