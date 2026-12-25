import type { ReactNode, RefObject } from "react";
import type { CollectionViewMode } from "../../../components";
import { refreshCommand, selectAllCommand, usePagePanel, viewCommand } from "../../../components/page";
import { zhCN } from "../../../locales/zh-CN";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

interface Options {
  page: RefObject<HTMLElement | null>;
  hostedInLibrary: boolean;
  /** Which part of 片单 is open: the overview, one 片单 (or a folder in it), or one work. */
  surface: "overview" | "collection" | "work";
  view: CollectionViewMode;
  onView: (view: CollectionViewMode) => void;
  onNewCollection: () => void;
  onRefresh: () => void;
  /** Absent where the header has no 从云盘导入… button. */
  onImport?: () => void;
  selectableIds: readonly string[];
  selectedIds: readonly string[];
  onSelectIds: (ids: string[]) => void;
  onDelete?: () => void;
  onBack: () => void;
}

/** RCM-2/KBD-1: the page menu and the keys of 片单, the empty part of the tree included. */
export function useCollectionPageMenu({ page, hostedInLibrary, surface, view, onView, onNewCollection, onRefresh, onImport, selectableIds, selectedIds, onSelectIds, onDelete, onBack }: Options): ReactNode {
  const t = collectionsCopy(hostedInLibrary);
  const listed = surface === "collection";
  return usePagePanel({
    page, menuLabel: t.blankContextLabel,
    commands: [
      { id: "create", icon: "plus", label: t.create, onSelect: onNewCollection },
      refreshCommand({ label: t.refresh, onSelect: onRefresh }),
      listed && selectAllCommand({ ids: selectableIds, selectedIds, onChange: onSelectIds, label: zhCN.shell.components.selectAllLabel }),
      listed && viewCommand({ viewMode: view, toGridLabel: t.switchToPoster, toListLabel: t.switchToList, onChange: onView }),
      listed && onImport && { id: "import", icon: "plus", label: t.importFromDrive, onSelect: onImport },
    ],
    selection: { count: selectedIds.length, onDelete },
    onBack: surface === "overview" ? undefined : onBack,
  });
}
