import { createPortal } from "react-dom";
import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

/** LIB2-6/R-LIB6: the import control is the same one Files uses for 新建文件夹
 *  (`Button variant="secondary" className="mp-toolbar-action"` + plus icon),
 *  portaled into the shell toolbar only while 影库 is the active page.
 *  H0-N2: the label is longer than 新建文件夹, so the action sizes to its content
 *  instead of the fixed 136 px (library-overlays.css) and the plus never clips. */
export function LibraryImportAction({ host, active, onImport }: {
  host: HTMLDivElement | null;
  active: boolean;
  onImport: () => void;
}) {
  if (!host || !active) return null;
  return createPortal(
    <Button variant="secondary" className="mp-toolbar-action mp-library-import-action"
      aria-label={zhCN.library.import} onClick={onImport}>
      <Icon name="plus" size={16} />
      <span>{zhCN.library.import}</span>
    </Button>,
    host,
  );
}
