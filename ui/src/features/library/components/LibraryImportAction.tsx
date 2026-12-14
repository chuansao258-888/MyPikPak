import { createPortal } from "react-dom";
import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

/** LIB2-6/R-LIB6: the import control is the same one Files uses for 新建文件夹
 *  (`Button variant="secondary" className="mp-toolbar-action"` + plus icon),
 *  portaled into the shell toolbar only while 影库 is the active page. */
export function LibraryImportAction({ host, active, onImport }: {
  host: HTMLDivElement | null;
  active: boolean;
  onImport: () => void;
}) {
  if (!host || !active) return null;
  return createPortal(
    <Button variant="secondary" className="mp-toolbar-action" onClick={onImport}>
      <Icon name="plus" size={16} />
      <span>{zhCN.library.import}</span>
    </Button>,
    host,
  );
}
