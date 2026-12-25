import { useCallback, useContext, useMemo } from "react";
import { Button, FolderPickerDialog } from "../../../components";
import { FolderPickerContext } from "../../../components/FolderPickerDialog";
import { CollectionImportDialog } from "../../../components/import/CollectionImportDialog";
import { useImportBrowser, type ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { zhCN } from "../../../locales/zh-CN";
import { OrganizeDialog } from "./OrganizeDialog";
import type { OrganizeModel } from "./useOrganize";

const text = zhCN.library.organize;

interface Props {
  model: OrganizeModel;
  sessionId: string;
  accountKey: string;
  listDirectory: ImportBrowserOptions["listDirectory"];
}

/** LIB-B34: the shared pickers around the organize dialog — the folders one
 *  after the other, then the destination. */
// reuse-ignore: composes CollectionImportDialog and FolderPickerDialog for the organize flow
export function OrganizeFlow({ model, sessionId, accountKey, listDirectory }: Props) {
  const searchDrive = useContext(FolderPickerContext)?.searchFolderPage;
  const browser = useImportBrowser({
    open: model.sourcePickerOpen,
    sessionId,
    accountKey,
    collectionId: "library-organize",
    foldersOnly: true,
    listDirectory,
    searchDrive,
    labels: zhCN.shell.import,
  });
  const selectedIds = useMemo(() => [...browser.selected.keys()], [browser.selected]);
  const confirmSources = () => {
    void model.confirmSources([...browser.selected.values()].map((entry) => ({ id: entry.id, name: entry.name })));
  };
  const listFolders = useCallback(async (input: { parentId: string | null; cursor?: string | null; expectedSessionId: string }) => {
    const page = await listDirectory({
      parentId: input.parentId,
      cursor: input.cursor,
      expectedSessionId: input.expectedSessionId,
      filterCategory: "folder",
      foldersFirst: true,
      sortField: "name",
      sortDirection: "asc",
    });
    return {
      items: page.items.filter((entry) => entry.kind === "folder").map((entry) => ({ id: entry.id, name: entry.name })),
      nextCursor: page.nextCursor,
    };
  }, [listDirectory]);

  return (
    <>
      <OrganizeDialog model={model} />
      <CollectionImportDialog
        open={model.sourcePickerOpen}
        collectionName={zhCN.library.title}
        title={text.sourcePickerTitle}
        foldersOnly
        browser={browser}
        onClose={() => model.setSourcePickerOpen(false)}
        onConfirm={confirmSources}
        labels={zhCN.shell.import}
        footer={(
          <footer className="mp-dialog-footer mp-import-footer">
            <div aria-live="polite">{zhCN.library.selectedFolders(selectedIds.length)}</div>
            <div className="mp-import-actions">
              <Button variant="secondary" data-dialog-cancel>{zhCN.library.cancel}</Button>
              <Button data-dialog-confirm variant="primary" disabled={selectedIds.length === 0} onClick={confirmSources}>
                {text.sourcePickerConfirm(selectedIds.length)}
              </Button>
            </div>
          </footer>
        )}
      />
      <FolderPickerDialog
        open={model.destinationPickerOpen}
        mode="move"
        sourceIds={model.folders.map((folder) => folder.id)}
        allowRoot={false}
        sessionId={sessionId}
        labels={folderPickerLabels(zhCN.files, {
          title: text.destinationPickerTitle,
          confirmLabel: text.destinationPickerConfirm,
        })}
        listFolders={listFolders}
        originElement={null}
        onClose={() => model.setDestinationPickerOpen(false)}
        onConfirm={model.confirmDestination}
      />
    </>
  );
}
