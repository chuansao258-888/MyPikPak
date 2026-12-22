import type { Dispatch, SetStateAction } from "react";
import { Icon, MenuItem, type SelectionAction, type CollectionViewMode } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import { CollectionImportHost, type CollectionImportHostProps, type ImportSearchInput, type ImportSearchOutput } from "../../../components/import";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import type { DriveEntry } from "../../../domain/drive";
import { zhCN } from "../../../locales/zh-CN";
import type { CollectionDeletePrompt } from "../hooks/useCollectionDeletion";
import type { CollectionBlankContext, CollectionCardContext } from "../hooks/useCollectionSelection";
import type { CollectionPreferences } from "../collectionPreferences";
import { CollectionDeleteDialog } from "./CollectionDeleteDialog";
import { CollectionEntryMenu, type CollectionContextMenu } from "./CollectionEntryMenu";
import { CollectionPickerDialog } from "./CollectionPickerDialog";
import { CollectionTrashDialog } from "./CollectionTrashDialog";

const t = zhCN.collections;

interface Props {
  port: CollectionsPort;
  sessionId: string;
  accountKey: string;
  listDirectory?: CollectionImportHostProps["listDirectory"];
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
  activeCollection?: CollectionNode;
  activeId: string | null;
  view: CollectionViewMode;
  updatePreferences: (update: (current: CollectionPreferences) => CollectionPreferences) => void;
  onRefresh: () => void;
  flashEntries: (entryIds: string[]) => void;
  context: CollectionContextMenu | null;
  setContext: Dispatch<SetStateAction<CollectionContextMenu | null>>;
  chosen: DriveEntry[];
  onOpen: (entry: DriveEntry) => void;
  onReveal?: (entry: DriveEntry) => void;
  actionGroups: readonly (readonly SelectionAction[])[];
  collectionContext: CollectionCardContext | null;
  setCollectionContext: Dispatch<SetStateAction<CollectionCardContext | null>>;
  openCollectionCard: (id: string) => void;
  blankContext: CollectionBlankContext | null;
  setBlankContext: Dispatch<SetStateAction<CollectionBlankContext | null>>;
  setCreateRootRequest: Dispatch<SetStateAction<number>>;
  picker: string[] | null;
  setPicker: Dispatch<SetStateAction<string[] | null>>;
  importOpen: boolean;
  setImportOpen: Dispatch<SetStateAction<boolean>>;
  deletePrompt: CollectionDeletePrompt | null;
  setDeletePrompt: Dispatch<SetStateAction<CollectionDeletePrompt | null>>;
  confirmDelete: () => Promise<void>;
  confirm: boolean;
  selectedCount: number;
  setConfirm: Dispatch<SetStateAction<boolean>>;
  trash: () => Promise<void>;
}

// reuse-ignore: composes the page menus and dialogs; folder picking stays in FolderPickerDialog
export function CollectionDialogs({
  port,
  sessionId,
  accountKey,
  listDirectory,
  searchDrive,
  onPublishFeedback,
  activeCollection,
  activeId,
  view,
  updatePreferences,
  onRefresh,
  flashEntries,
  context,
  setContext,
  chosen,
  onOpen,
  onReveal,
  actionGroups,
  collectionContext,
  setCollectionContext,
  openCollectionCard,
  blankContext,
  setBlankContext,
  setCreateRootRequest,
  picker,
  setPicker,
  importOpen,
  setImportOpen,
  deletePrompt,
  setDeletePrompt,
  confirmDelete,
  confirm,
  selectedCount,
  setConfirm,
  trash,
}: Props) {
  return <>
    {context && <CollectionEntryMenu menu={context} chosen={chosen} onOpen={onOpen} onReveal={onReveal} selectionActions={actionGroups}
      onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }} />}
    {collectionContext && <DriveMenu className="mp-context-menu" label={t.collectionContextLabel(collectionContext.name)} anchor={collectionContext.anchor}
      point={{ x: collectionContext.x, y: collectionContext.y }}
      onClose={(restore) => { if (restore) collectionContext.anchor.focus({ preventScroll: true }); setCollectionContext(null); }}>
      <MenuItem onClick={() => {
        const id = collectionContext.id;
        setCollectionContext(null);
        openCollectionCard(id);
      }}>{t.open}</MenuItem>
    </DriveMenu>}
    {blankContext ? (
      <DriveMenu className="mp-context-menu" label={t.blankContextLabel} anchor={blankContext.anchor} dismissOnAnchorClick
        point={{ x: blankContext.x, y: blankContext.y }}
        onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
        {!activeId ? (
          <MenuItem onClick={() => { setBlankContext(null); setCreateRootRequest((value) => value + 1); }}>
            <Icon name="plus" size={16} />{t.create}
          </MenuItem>
        ) : (
          <>
            {listDirectory ? (
              <MenuItem onClick={() => { setBlankContext(null); setImportOpen(true); }}>
                <Icon name="plus" size={16} />{t.importFromDrive}
              </MenuItem>
            ) : null}
            <MenuItem onClick={() => { setBlankContext(null); updatePreferences((old) => ({ ...old, view: old.view === "grid" ? "list" : "grid" })); }}>
              <Icon name={view === "grid" ? "list" : "grid"} size={16} />{view === "grid" ? t.switchToList : t.switchToPoster}
            </MenuItem>
          </>
        )}
        <MenuItem onClick={() => { setBlankContext(null); onRefresh(); }}>
          <Icon name="refresh" size={16} />{t.refresh}
        </MenuItem>
      </DriveMenu>
    ) : null}
    {picker && <CollectionPickerDialog port={port} sessionId={sessionId} accountKey={accountKey} entryIds={picker} onClose={() => setPicker(null)} onSaved={(changedIds) => {
      flashEntries(changedIds);
    }} />}
    {activeCollection && listDirectory ? <CollectionImportHost open={importOpen} port={port} listDirectory={listDirectory} searchDrive={searchDrive} sessionId={sessionId} accountKey={accountKey} collection={{ id: activeCollection.collectionId, name: activeCollection.name }} originElement={document.activeElement as HTMLElement} onClose={() => setImportOpen(false)} onImported={(ids) => flashEntries(ids)} publishFeedback={onPublishFeedback} labels={zhCN.shell.import} /> : null}
    {deletePrompt && <CollectionDeleteDialog name={deletePrompt.node.name} preview={deletePrompt.preview} onCancel={() => { deletePrompt.reject(new Error("cancelled")); setDeletePrompt(null); }} onConfirm={() => void confirmDelete()} />}
    <CollectionTrashDialog open={confirm} count={selectedCount} onClose={() => setConfirm(false)} onConfirm={() => void trash()} />
  </>;
}
