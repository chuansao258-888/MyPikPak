import { DriveMenu } from "../../../components/DriveMenu";
import { Icon, SelectionActionMenuItems, type SelectionAction } from "../../../components";
import type { DriveEntry } from "../../../domain/drive";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.collections;


export interface CollectionContextMenu { x: number; y: number; anchor: HTMLElement }
interface Props {
  menu: CollectionContextMenu; chosen: DriveEntry[]; onOpen?: (entry: DriveEntry) => void; onReveal?: (entry: DriveEntry) => void;
  selectionActions?: readonly (readonly SelectionAction[])[];
  onClose: (restoreFocus: boolean) => void;
}

export function CollectionEntryMenu({ menu, chosen, onOpen, onReveal, selectionActions = [], onClose }: Props) {
  const close = () => onClose(false);
  const actionById = new Map(selectionActions.flat().map((action) => [action.id, action]));
  const actionsFor = (ids: string[]) => ids.map((id) => actionById.get(id))
    .filter((action): action is SelectionAction => Boolean(action));
  return <DriveMenu className="mp-context-menu" label={t.entryMenuLabel} anchor={menu.anchor}
    point={{ x: menu.x, y: menu.y }} onClose={onClose}>
    {chosen.length === 1 && onOpen && <button type="button" role="menuitem" onClick={() => { close(); onOpen(chosen[0]!); }}><Icon name="folder-open" size={16} />{t.open}</button>}
    <SelectionActionMenuItems groups={[actionsFor(["download", "share"])]} onSelect={(action) => { close(); action.onSelect(); }} />
    {chosen.length === 1 && onReveal && <button type="button" role="menuitem" onClick={() => { close(); onReveal(chosen[0]!); }}><Icon name="folder" size={16} />{t.openInFolder}</button>}
    <SelectionActionMenuItems groups={[actionsFor(["batch-rename", "remove", "collections", "trash"])]} onSelect={(action) => { close(); action.onSelect(); }} />
  </DriveMenu>;
}
