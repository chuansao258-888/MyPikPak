import type { SidebarNavEntry } from "../components";
import { zhCN } from "../locales/zh-CN";

export type AppRoute =
  | "files" | "transfers" | "trash" | "shares" | "cloud" | "archive"
  | "recent" | "starred" | "search" | "external";

interface FacetNavItemsOptions {
  activePage: AppRoute;
  canListFacet: boolean;
  onNavigate: (page: "recent" | "starred") => void;
}

interface SidebarNavItemsOptions extends FacetNavItemsOptions {
  hasTransfers: boolean;
  transferBadge: number;
  showTrash: boolean;
  canListShares: boolean;
  onFiles: () => void;
  onTransfers: () => void;
  onTrash: () => void;
  onNavigate: (page: "recent" | "starred" | "shares") => void;
}

export function createSidebarNavItems({
  activePage,
  canListFacet,
  hasTransfers,
  transferBadge,
  showTrash,
  canListShares,
  onFiles,
  onTransfers,
  onTrash,
  onNavigate,
}: SidebarNavItemsOptions): SidebarNavEntry[] {
  return [
    {
      id: "all-files",
      label: zhCN.shell.navAllFiles,
      icon: "grid",
      active: activePage === "files" || activePage === "search" || activePage === "external",
      onSelect: onFiles,
    },
    ...createFacetNavItems({ activePage, canListFacet, onNavigate }),
    ...(hasTransfers ? [{
      id: "transfers",
      label: zhCN.shell.navTransfers,
      subtitle: zhCN.shell.navTransfersSubtitle,
      icon: "download" as const,
      badge: transferBadge,
      active: activePage === "transfers",
      onSelect: onTransfers,
    }] : []),
    ...(showTrash ? [{
      id: "trash",
      label: zhCN.shell.navTrash,
      icon: "trash" as const,
      active: activePage === "trash",
      onSelect: onTrash,
    }] : []),
    ...(canListShares ? [{
      id: "shares",
      label: zhCN.shell.navShares,
      icon: "share" as const,
      active: activePage === "shares",
      onSelect: () => onNavigate("shares"),
    }] : []),
  ];
}

/** M7-D02 facet entries remain conditional on the drive port capability. */
export function createFacetNavItems({
  activePage,
  canListFacet,
  onNavigate,
}: FacetNavItemsOptions): SidebarNavEntry[] {
  if (!canListFacet) return [];

  return [
    {
      id: "recent",
      label: zhCN.shell.navRecent,
      icon: "clock",
      active: activePage === "recent",
      onSelect: () => onNavigate("recent"),
    },
    {
      id: "starred",
      label: zhCN.shell.navStarred,
      icon: "star",
      active: activePage === "starred",
      onSelect: () => onNavigate("starred"),
    },
  ];
}
