import { useEffect, useMemo, useState } from "react";
import type { LibraryPort } from "../../../domain/library";
import { useImportBrowser, type ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import { CollectionImportDialog } from "../../../components/import/CollectionImportDialog";
import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
export function LibraryRootsDialog({ open, sessionId, accountKey, listDirectory, libraryPort, onClose, onConfirm }: { open: boolean; sessionId: string; accountKey: string; listDirectory: ImportBrowserOptions["listDirectory"]; libraryPort: LibraryPort; onClose: () => void; onConfirm: (ids: string[]) => void }) {
  const [error, setError] = useState("");
  const browser = useImportBrowser({ open, sessionId, accountKey, collectionId: "library-roots", foldersOnly: true, getMembers: (input) => libraryPort.rootsContains(input), listDirectory });
  const selectedIds = useMemo(() => [...browser.selected.keys()], [browser.selected]);
  const [mergeCount, setMergeCount] = useState(0);
  useEffect(() => {
    let active = true;
    if (!open || selectedIds.length === 0) { setMergeCount(0); return; }
    void (async () => {
      const pending = [...selectedIds];
      const descendants = new Set<string>();
      while (pending.length > 0 && descendants.size < 20_000) {
        const parentId = pending.shift()!;
        let cursor: string | null = null;
        do {
          const page = await listDirectory({ parentId, cursor, expectedSessionId: sessionId, localOnly: true, filterCategory: "folder", foldersFirst: true, sortField: "name", sortDirection: "asc" });
          for (const folder of page.items) { descendants.add(folder.id); pending.push(folder.id); }
          cursor = page.nextCursor;
        } while (cursor && active);
      }
      const descendantIds = [...descendants];
      const existing: string[] = [];
      for (let offset = 0; offset < descendantIds.length; offset += 500) {
        existing.push(...await libraryPort.rootsContains({ expectedSessionId: sessionId, entryIds: descendantIds.slice(offset, offset + 500) }));
      }
      if (active) setMergeCount(new Set(existing).size);
    })().catch(() => { if (active) setMergeCount(0); });
    return () => { active = false; };
  }, [libraryPort, listDirectory, open, selectedIds, sessionId]);
  const footer = <footer className="mp-dialog-footer mp-import-footer"><span aria-live="polite">已选 {selectedIds.length} 个文件夹　·　内容类型：番号{mergeCount > 0 ? <span className="mp-library-merge-notice">　{zhCN.library.mergeNotice(mergeCount)}</span> : null}{error ? <span role="alert">　{error}</span> : null}</span><div className="mp-import-actions"><Button variant="secondary" onClick={onClose}>取消</Button><Button variant="primary" disabled={!selectedIds.length} onClick={() => { setError(""); onConfirm(selectedIds); }}><Icon name="plus" size={16} />导入</Button></div></footer>;
  return <CollectionImportDialog open={open} collectionName="影库" title="导入到影库" foldersOnly browser={browser} pending={false} error={error} onClose={onClose} onConfirm={() => onConfirm(selectedIds)} footer={footer} />;
}
