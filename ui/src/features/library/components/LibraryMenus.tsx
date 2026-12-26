import { SelectionActionMenuItems, type SelectionAction } from "../../../components";
import { DriveMenu, DriveMenuSeparator } from "../../../components/DriveMenu";
import { MenuItem } from "../../../components/MenuItem";
import { zhCN } from "../../../locales/zh-CN";
import type { OrganizeMenuAction } from "../organize/useOrganize";

interface Props {
  menuAnchor: HTMLButtonElement | null;
  onCloseMenu: () => void;
  compactImport: boolean;
  unfinishedWrites: number;
  onImport: () => void;
  /** SCT-7: opens the page 刮削, where the unfinished writes stand first. */
  onViewUnfinished: () => void;
  onManage: () => void;
  /** LIB-B34: 整理文件夹… and the run-dependent 继续 / 撤销 entries. */
  onOrganize: () => void;
  organizeActions: readonly OrganizeMenuAction[];
  context: { anchor: HTMLElement; x: number; y: number } | null;
  selectedCount: number;
  onCloseContext: () => void;
  actionGroups: readonly (readonly SelectionAction[])[];
}

// reuse-ignore: composes DriveMenu and MenuItem for the library page; SortMenu is a radio-option control
export function LibraryMenus({
  menuAnchor,
  onCloseMenu,
  compactImport,
  unfinishedWrites,
  onImport,
  onViewUnfinished,
  onManage,
  onOrganize,
  organizeActions,
  context,
  selectedCount,
  onCloseContext,
  actionGroups,
}: Props) {
  return <>
    {menuAnchor && (
      <DriveMenu
        className="mp-library-root-menu"
        label={zhCN.library.libraryOperations}
        anchor={menuAnchor}
        placement="bottom-end"
        offset={4}
        onClose={onCloseMenu}
      >
        {/* R-LIB6: a compact window keeps 导入… in the header's ··· menu. */}
        {compactImport && <MenuItem onClick={onImport}>{zhCN.library.import}</MenuItem>}
        {unfinishedWrites > 0 && <MenuItem onClick={onViewUnfinished}>{zhCN.library.scrape.viewIncompleteWrites(unfinishedWrites)}</MenuItem>}
        <DriveMenuSeparator />
        <MenuItem onClick={onOrganize}>{zhCN.library.organize.menu}</MenuItem>
        {organizeActions.map((action) => <MenuItem key={action.id} onClick={action.onClick}>{action.label}</MenuItem>)}
        <MenuItem onClick={onManage}>
          {zhCN.library.manageRoots}
        </MenuItem>
      </DriveMenu>
    )}
    {context && selectedCount > 0 && <DriveMenu className="mp-context-menu"
      label={zhCN.library.scrape.start} anchor={context.anchor} point={{ x: context.x, y: context.y }}
      onClose={onCloseContext}>
      <SelectionActionMenuItems groups={actionGroups} />
    </DriveMenu>}
  </>;
}
