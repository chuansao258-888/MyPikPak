import { SelectionActionMenuItems, type SelectionAction } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import { MenuItem } from "../../../components/MenuItem";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  menuAnchor: HTMLButtonElement | null;
  onCloseMenu: () => void;
  compactImport: boolean;
  opsCount: number;
  jobOpen: boolean;
  onImport: () => void;
  onViewProgress: () => void;
  onManage: () => void;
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
  opsCount,
  jobOpen,
  onImport,
  onViewProgress,
  onManage,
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
        {opsCount > 0 && !jobOpen && <MenuItem onClick={onViewProgress}>{zhCN.library.scrape.viewIncompleteWrites(opsCount)}</MenuItem>}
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
