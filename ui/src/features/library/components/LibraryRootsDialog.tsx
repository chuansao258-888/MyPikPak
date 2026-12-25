import { useCallback, useContext, useEffect, useMemo, useState } from "react";
import type { LibraryPort } from "../../../domain/library";
import { useImportBrowser, type ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import { FolderPickerContext } from "../../../components/FolderPickerDialog";
import { CollectionImportDialog } from "../../../components/import/CollectionImportDialog";
import { Button, Icon, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  open: boolean;
  sessionId: string;
  accountKey: string;
  listDirectory: ImportBrowserOptions["listDirectory"];
  libraryPort: LibraryPort;
  onClose: () => void;
  onConfirm: (ids: string[]) => void;
}

/** LIB-B01 import dialog: shared dialog in foldersOnly mode; existing roots
 *  disabled; footer shows selection, content kind and the merge notice. */
export function LibraryRootsDialog({ open, sessionId, accountKey, listDirectory, libraryPort, onClose, onConfirm }: Props) {
  const [error, setError] = useState("");
  const searchDrive = useContext(FolderPickerContext)?.searchFolderPage;
  const getMembers = useCallback<NonNullable<ImportBrowserOptions["getMembers"]>>((input) => libraryPort.rootsContains(input), [libraryPort]);
  const browser = useImportBrowser({
    open,
    sessionId,
    accountKey,
    collectionId: "library-roots",
    foldersOnly: true,
    getMembers,
    listDirectory,
    searchDrive,
    labels: zhCN.shell.import,
  });
  const selectedIds = useMemo(() => [...browser.selected.keys()], [browser.selected]);
  const [mergeCount, setMergeCount] = useState(0);

  useEffect(() => {
    let active = true;
    if (!open || selectedIds.length === 0) {
      setMergeCount(0);
      return;
    }
    const timer = window.setTimeout(() => {
      void libraryPort.rootsMergeCount({ expectedSessionId: sessionId, folderIds: selectedIds }).then((count) => {
        if (active) setMergeCount(count);
      }).catch(() => {
      if (active) {
        setMergeCount(0);
      }
      });
    }, 150);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [libraryPort, open, selectedIds, sessionId]);

  const confirm = () => onConfirm(selectedIds);
  const footer = (
    <footer className="mp-dialog-footer mp-import-footer">
      <div aria-live="polite">
        {zhCN.library.selectedFolders(selectedIds.length)}
        {mergeCount > 0 && <span className="mp-library-merge-notice">　{zhCN.library.mergeNotice(mergeCount)}</span>}
        {error && <InlineNotice tone="error" message={error} />}
      </div>
      <div className="mp-import-actions">
        <Button variant="secondary" onClick={onClose}>
          {zhCN.library.cancel}
        </Button>
        <Button data-dialog-confirm variant="primary" disabled={!selectedIds.length} onClick={() => {
          setError("");
          confirm();
        }}>
          <Icon name="plus" size={16} />
          {zhCN.library.importAction}
        </Button>
      </div>
    </footer>
  );
  return (
    <CollectionImportDialog
      open={open}
      collectionName={zhCN.library.title}
      title={zhCN.library.importToLibrary}
      foldersOnly
      browser={browser}
      pending={false}
      error={error}
      onClose={onClose}
      onConfirm={confirm}
      footer={footer}
      labels={zhCN.shell.import}
    />
  );
}
