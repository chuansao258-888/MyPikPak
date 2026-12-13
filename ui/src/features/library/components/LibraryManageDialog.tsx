import { Button, Dialog } from "../../../components";
import type { LibraryRoot } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  open: boolean;
  roots: LibraryRoot[];
  locations: Record<string, { name: string; path: string }>;
  workCounts: Record<string, number>;
  onClose: () => void;
  onRemove: (root: LibraryRoot) => void;
  onImport: () => void;
}

/** LIB1A-F07 「管理影库文件夹」: roots by folder name + path, per-row remove
 *  (cloud data untouched), empty list offers the import entry. */
export function LibraryManageDialog({ open, roots, locations, workCounts, onClose, onRemove, onImport }: Props) {
  return (
    <Dialog open={open} labelledBy="library-roots-title" onClose={onClose}>
      <header className="mp-dialog-header">
        <h2 id="library-roots-title">{zhCN.library.manageRoots}</h2>
      </header>
      {roots.length ? (
        roots.map((root) => {
          const location = locations[root.rootId];
          return (
            <div key={root.rootId} className="mp-library-root-row">
              <div>
                <strong>{location?.name ?? root.rootId}</strong>
                <small>{location?.path ?? "正在读取本地索引…"}</small>
                <small>番号 · {workCounts[root.rootId] ?? 0} 部作品</small>
              </div>
              <button
                type="button"
                title="只从影库移除，云盘文件保持不变"
                onClick={() => onRemove(root)}
              >
                移除
              </button>
            </div>
          );
        })
      ) : (
        <div className="mp-library-roots-empty">
          <p>{zhCN.library.noRoots}</p>
          <Button
            variant="primary"
            onClick={() => {
              onClose();
              onImport();
            }}
          >
            {zhCN.library.import}
          </Button>
        </div>
      )}
    </Dialog>
  );
}
