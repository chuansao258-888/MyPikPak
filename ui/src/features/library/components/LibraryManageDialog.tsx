import { Button, Dialog, EmptyState } from "../../../components";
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
  const text = zhCN.library.ui.manage;
  return (
    <Dialog open={open} labelledBy="library-roots-title" onClose={onClose}
      footer={<Button variant="secondary" onClick={onClose}>{zhCN.common.close}</Button>}>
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
                <small>{location?.path ?? text.indexing}</small>
                <small>{text.contentKind(workCounts[root.rootId] ?? 0)}</small>
              </div>
              <Button
                variant="secondary"
                size="sm"
                tone="danger"
                title={text.removeHint}
                onClick={() => onRemove(root)}
              >
                {text.remove}
              </Button>
            </div>
          );
        })
      ) : (
        <EmptyState
          icon="folder"
          title={zhCN.library.noRoots}
          description=""
          action={<Button
            variant="primary"
            onClick={() => {
              onClose();
              onImport();
            }}
          >
            {zhCN.library.import}
          </Button>}
        />
      )}
    </Dialog>
  );
}
