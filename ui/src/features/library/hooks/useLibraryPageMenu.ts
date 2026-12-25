import type { ReactNode, RefObject } from "react";
import { refreshCommand, selectAllCommand, usePagePanel } from "../../../components/page";
import { zhCN } from "../../../locales/zh-CN";

interface Options {
  page: RefObject<HTMLElement | null>;
  active: boolean;
  onRefresh: () => void;
  /** The poster wall of 作品 or of one 演员/系列/厂商/标签; the other segments have no selection. */
  wall: { ids: readonly string[]; selectedIds: readonly string[]; onSelectIds: (ids: string[]) => void } | null;
  /** 获取全部 stands in the header of 作品 only; `run` is absent while it cannot start. */
  scrapeAll: { run?: () => void } | null;
  onImport: () => void;
  onManage: () => void;
  onBack?: () => void;
}

/** RCM-2/KBD-1: the page menu and the keys of 影库; 片单 brings its own (useCollectionPageMenu). */
export function useLibraryPageMenu({ page, active, onRefresh, wall, scrapeAll, onImport, onManage, onBack }: Options): ReactNode {
  return usePagePanel({
    page, active, onBack, menuLabel: zhCN.library.blankMenuLabel,
    commands: [
      refreshCommand({ label: zhCN.files.refreshLabel, onSelect: onRefresh }),
      wall && selectAllCommand({ ids: wall.ids, selectedIds: wall.selectedIds, onChange: wall.onSelectIds, label: zhCN.shell.components.selectAllLabel }),
      scrapeAll && { id: "scrape-all", icon: "sparkle", label: zhCN.library.scrape.all, disabled: !scrapeAll.run, onSelect: () => scrapeAll.run?.() },
      { id: "import", icon: "plus", label: zhCN.library.import, onSelect: onImport },
      { id: "manage", icon: "folder", label: zhCN.library.manageRoots, onSelect: onManage },
    ],
  });
}
