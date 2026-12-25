import type { SidebarNavEntry } from "../components";
import { zhCN } from "../locales/zh-CN";

export type AppRoute =
  | "files" | "transfers" | "trash" | "shares" | "cloud" | "archive" | "duplicates"
  | "recent" | "starred" | "pinned" | "search" | "external" | "history" | "library" | "collections";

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
  hasHistory?: boolean;
  hasLibrary?: boolean;
  hasCollections?: boolean;
  hasPins?: boolean;
  onFiles: () => void;
  onTransfers: () => void;
  onTrash: () => void;
  onNavigate: (page: "recent" | "starred" | "pinned" | "shares" | "history" | "library") => void;
}

export function createSidebarNavItems({
  activePage,
  canListFacet,
  hasTransfers,
  transferBadge,
  showTrash,
  canListShares,
  hasHistory = false,
  hasLibrary = false,
  hasCollections = false,
  hasPins = false,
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
    // PIN-1-R1: a single normal nav entry; the pinned names live in the content area.
    ...(hasPins ? [{ id: "pinned", label: zhCN.shell.navPinned, icon: "pin" as const, active: activePage === "pinned", onSelect: () => onNavigate("pinned") }] : []),
    ...(hasLibrary || hasCollections ? [{ id: "collections", label: zhCN.shell.navLibrary, icon: "collection" as const, active: activePage === "library", onSelect: () => onNavigate("library") }] : []),
    ...(hasTransfers ? [{
      id: "transfers",
      label: zhCN.shell.navTransfers,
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
    ...(hasHistory ? [{
      id: "history",
      label: zhCN.shell.navHistory,
      icon: "history" as const,
      active: activePage === "history",
      onSelect: () => onNavigate("history"),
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
