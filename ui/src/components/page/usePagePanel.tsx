import { useContext, useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { DriveMenu } from "../DriveMenu";
import { Icon } from "../Icon";
import { KeepAliveActiveContext, SelectionActionMenuItems } from "../SelectionActionBar";
import { PAGE_KEYS, useShortcut, type ShortcutHandler } from "../shortcuts";
import { focusPageList } from "./focusPageList";
import { NEW_FOLDER_COMMAND, REFRESH_COMMAND, SELECT_ALL_COMMAND, type PageCommand } from "./pageCommands";
import { isLayerOpen, isPagePoint, isTextField } from "./panelRegion";

export interface PagePanelOptions {
  page: RefObject<HTMLElement | null>;
  /** Accessible name of the page menu. */
  menuLabel: string;
  /** The actions of the page header, in its order; `null` for one this page does not have. */
  commands: readonly (PageCommand | null | undefined | false)[];
  /** A page inside another one (影库 segments) switches its panel off here; hidden kept pages are off anyway. */
  active?: boolean;
  /** Pages with a multi-selection: the primary removal and the rename of the selection bar (CONS-R5). */
  selection?: { count: number; onDelete?: () => void; onRename?: () => void };
  /** KBD-4: one folder up or one step back; absent at the root. */
  onBack?: () => void;
}

const focusedElement = () => (document.activeElement instanceof HTMLElement && document.activeElement !== document.body
  ? document.activeElement : null);

interface OpenMenu { x: number; y: number; origin: HTMLElement; token: number }

/**
 * LC-47/LC-48: the one place that lets the whole panel of a page answer. A right click outside the
 * items opens the page menu (RCM-1, RCM-2) and the keys work wherever the focus is (KBD-1, KBD-4).
 * Returns the menu; the page renders it.
 */
// reuse-ignore: page menu and page keys; draws its entries with SelectionActionMenuItems
export function usePagePanel({ page, menuLabel, commands, active = true, selection, onBack }: PagePanelOptions): ReactNode {
  const enabled = useContext(KeepAliveActiveContext) && active;
  const entries = commands.filter((command): command is PageCommand => Boolean(command));
  const latest = useRef({ entries, selection, onBack });
  latest.current = { entries, selection, onBack };
  const [menu, setMenu] = useState<OpenMenu | null>(null);

  useEffect(() => {
    if (!enabled) {
      setMenu(null);
      return undefined;
    }
    // On the body: React has already offered the click to the items, and the document-wide block
    // of the web view's own menu comes later. An item that opened its menu has prevented the default.
    const handleContextMenu = (event: MouseEvent) => {
      const origin = page.current;
      if (event.defaultPrevented || !origin || !isPagePoint(origin, event.target)) return;
      event.preventDefault();
      setMenu((previous) => ({ x: event.clientX, y: event.clientY, origin, token: (previous?.token ?? 0) + 1 }));
    };
    document.body.addEventListener("contextmenu", handleContextMenu);
    return () => document.body.removeEventListener("contextmenu", handleContextMenu);
  }, [enabled, page]);

  /** False when the page has no such command or it cannot run now. */
  const runCommand = (id: string): boolean => {
    const command = latest.current.entries.find((entry) => entry.id === id);
    if (!command || command.disabled || !page.current) return false;
    if (command.onKey) command.onKey();
    else command.onSelect(focusedElement() ?? page.current);
    return true;
  };
  // The keys keep their text meaning in a text field, and a held key or an open layer runs nothing.
  const pageKey = (run: () => void): ShortcutHandler => ({ event, repeat }) => {
    if (isTextField(event.target)) return;
    event.preventDefault();
    if (!repeat && !isLayerOpen()) run();
  };
  const everywhere = { enabled, allowInEditable: true, repeat: true, preventDefault: false };

  useShortcut("page.select-all", PAGE_KEYS.selectAll.chords, pageKey(() => {
    if (runCommand(SELECT_ALL_COMMAND) && page.current) focusPageList(page.current);
  }), everywhere);
  useShortcut("page.delete", PAGE_KEYS.remove.chords, pageKey(() => {
    if (latest.current.selection?.count) latest.current.selection.onDelete?.();
  }), everywhere);
  useShortcut("page.rename", PAGE_KEYS.rename.chords, pageKey(() => {
    if (latest.current.selection?.count === 1) latest.current.selection.onRename?.();
  }), everywhere);
  useShortcut("page.new-folder", PAGE_KEYS.newFolder.chords, pageKey(() => { runCommand(NEW_FOLDER_COMMAND); }), everywhere);
  useShortcut("page.back", PAGE_KEYS.back.chords, pageKey(() => latest.current.onBack?.()), everywhere);
  // Also from a text field, where these keys have no text meaning.
  useShortcut("page.refresh", PAGE_KEYS.refresh.chords, ({ repeat }) => {
    if (!repeat && !isLayerOpen()) runCommand(REFRESH_COMMAND);
  }, { enabled, allowInEditable: true, repeat: true });

  if (!menu || !enabled || entries.length === 0) return null;
  return (
    <DriveMenu label={menuLabel} anchor={menu.origin} dismissOnAnchorClick
      point={{ x: menu.x, y: menu.y }} reopenToken={menu.token}
      onClose={(restore) => { if (restore) menu.origin.focus({ preventScroll: true }); setMenu(null); }}>
      <SelectionActionMenuItems groups={[entries.map(({ id, icon, label, tone, disabled, onSelect }) => ({
        id, label, tone, disabled, icon: <Icon name={icon} size={16} />, onSelect: () => onSelect(menu.origin),
      }))]} onSelect={(action) => { setMenu(null); action.onSelect(); }} />
    </DriveMenu>
  );
}
