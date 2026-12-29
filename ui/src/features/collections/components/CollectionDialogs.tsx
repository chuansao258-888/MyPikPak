import { useState, type Dispatch, type SetStateAction } from "react";
import { MenuItem, type SelectionAction } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import { CollectionImportHost, type CollectionImportHostProps, type ImportSearchInput, type ImportSearchOutput } from "../../../components/import";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import type { DriveEntry } from "../../../domain/drive";
import { useStepAsideNotice } from "../../../components/feedback/useStepAsideNotice";
import { zhCN } from "../../../locales/zh-CN";
import { collectionsCopy } from "../../../locales/zh-CN/collections";
import type { CollectionDeletePrompt } from "../hooks/useCollectionDeletion";
import type { CollectionCardContext } from "../hooks/useCollectionSelection";
import { CollectionDeleteDialog } from "./CollectionDeleteDialog";
import { CollectionEntryMenu, type CollectionContextMenu } from "./CollectionEntryMenu";
import { CollectionPickerDialog, runCollectionPickerSave, type CollectionPickerSubmission } from "./CollectionPickerDialog";
import { CollectionTrashDialog } from "./CollectionTrashDialog";

interface Props {
  hostedInLibrary?: boolean;
  port: CollectionsPort;
  sessionId: string;
  accountKey: string;
  listDirectory?: CollectionImportHostProps["listDirectory"];
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
  activeCollection?: CollectionNode;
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
  hostedInLibrary = false,
  port,
  sessionId,
  accountKey,
  listDirectory,
  searchDrive,
  onPublishFeedback,
  activeCollection,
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
  const t = collectionsCopy(hostedInLibrary);
  const [pickerRestore, setPickerRestore] = useState<{ entryIds: string[]; changes: Record<string, boolean>; error: string } | null>(null);
  const notices = useStepAsideNotice({ publishFeedback: onPublishFeedback, sessionId });
  const handlePickerSubmit = (submission: CollectionPickerSubmission) => {
    void runCollectionPickerSave({
      port,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onSaved: (changedIds) => flashEntries(changedIds),
      onViewFailure: (changes, error) => {
        setPickerRestore({ entryIds: submission.entryIds, changes, error });
        setPicker(submission.entryIds);
      },
    });
  };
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
    {picker && <CollectionPickerDialog
      hostedInLibrary={hostedInLibrary}
      port={port}
      sessionId={sessionId}
      accountKey={accountKey}
      entryIds={picker}
      initialChanges={pickerRestore?.entryIds === picker ? pickerRestore.changes : undefined}
      initialError={pickerRestore?.entryIds === picker ? pickerRestore.error : undefined}
      onClose={() => { setPickerRestore(null); setPicker(null); }}
      onSubmit={handlePickerSubmit}
    />}
    {activeCollection && listDirectory ? <CollectionImportHost open={importOpen} port={port} listDirectory={listDirectory} searchDrive={searchDrive} sessionId={sessionId} accountKey={accountKey} collection={{ id: activeCollection.collectionId, name: activeCollection.name }} originElement={document.activeElement as HTMLElement} onClose={() => setImportOpen(false)} onImported={(ids) => flashEntries(ids)} publishFeedback={onPublishFeedback} labels={zhCN.shell.import} /> : null}
    {deletePrompt && <CollectionDeleteDialog hostedInLibrary={hostedInLibrary} name={deletePrompt.node.name} preview={deletePrompt.preview} onCancel={() => { deletePrompt.reject(new Error("cancelled")); setDeletePrompt(null); }} onConfirm={() => void confirmDelete()} />}
    <CollectionTrashDialog hostedInLibrary={hostedInLibrary} open={confirm} count={selectedCount} onClose={() => setConfirm(false)} onConfirm={() => void trash()} />
  </>;
}
