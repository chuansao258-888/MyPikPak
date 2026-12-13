import { useMemo, useState } from "react";
import type { LibraryPort } from "../../../domain/library";
import { useImportBrowser, type ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import { CollectionImportDialog } from "../../../components/import/CollectionImportDialog";
import { Button, Icon } from "../../../components";
export function LibraryRootsDialog({ open, sessionId, accountKey, listDirectory, libraryPort, onClose, onConfirm }: { open: boolean; sessionId: string; accountKey: string; listDirectory: ImportBrowserOptions["listDirectory"]; libraryPort: LibraryPort; onClose: () => void; onConfirm: (ids: string[]) => void }) {
  const [error, setError] = useState("");
  const browser = useImportBrowser({ open, sessionId, accountKey, collectionId: "library-roots", foldersOnly: true, getMembers: (input) => libraryPort.rootsContains(input), listDirectory });
  const selectedIds = useMemo(() => [...browser.selected.keys()], [browser.selected]);
  const footer = <footer className="mp-dialog-footer mp-import-footer"><span aria-live="polite">已选 {selectedIds.length} 个文件夹　·　内容类型：番号{error ? <span role="alert">　{error}</span> : null}</span><div className="mp-import-actions"><Button variant="secondary" onClick={onClose}>取消</Button><Button variant="primary" disabled={!selectedIds.length} onClick={() => { setError(""); onConfirm(selectedIds); }}><Icon name="plus" size={16} />导入</Button></div></footer>;
  return <CollectionImportDialog open={open} collectionName="影库" title="导入到影库" foldersOnly browser={browser} pending={false} error={error} onClose={onClose} onConfirm={() => onConfirm(selectedIds)} footer={footer} />;
}
