import { forwardRef, useImperativeHandle, useState } from "react";
import type { ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import type { LibraryEntity, LibraryFacetValue, LibraryPort, LibraryRoot } from "../../../domain/library";
import { LibraryManageDialog } from "./LibraryManageDialog";
import { LibraryRootsDialog } from "./LibraryRootsDialog";
import { BatchTagDialog, TagDeleteDialog, TagRenameDialog, type BatchTagWork } from "./TagDialogs";

export interface LibraryDialogsHandle {
  openRenameTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
  openDeleteTag: (tag: LibraryEntity, anchor: HTMLElement) => void;
  openBatchTag: (anchor: HTMLElement | null) => void;
}

interface Props {
  sessionId: string;
  accountKey: string;
  listDirectory: ImportBrowserOptions["listDirectory"];
  libraryPort: LibraryPort;
  rootsDialogOpen: boolean;
  onCloseRootsDialog: () => void;
  onConfirmRootsDialog: (ids: string[]) => void;
  manageOpen: boolean;
  roots: LibraryRoot[];
  rootLocations: Record<string, { name: string; path: string }>;
  workCounts: Record<string, number>;
  onCloseManage: () => void;
  onRemoveRoot: (root: LibraryRoot) => void;
  onImportFromManage: () => void;
  onRenameTagSaved: () => void;
  onDeleteTagSaved: () => void;
  batchWorks: BatchTagWork[];
  tagOptions: LibraryFacetValue[];
  onBatchSaved: () => void;
}

export const LibraryDialogs = forwardRef<LibraryDialogsHandle, Props>(function LibraryDialogs({
  sessionId,
  accountKey,
  listDirectory,
  libraryPort,
  rootsDialogOpen,
  onCloseRootsDialog,
  onConfirmRootsDialog,
  manageOpen,
  roots,
  rootLocations,
  workCounts,
  onCloseManage,
  onRemoveRoot,
  onImportFromManage,
  onRenameTagSaved,
  onDeleteTagSaved,
  batchWorks,
  tagOptions,
  onBatchSaved,
}, ref) {
  const [renameTag, setRenameTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [deleteTag, setDeleteTag] = useState<{ tag: LibraryEntity; anchor: HTMLElement | null } | null>(null);
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchAnchor, setBatchAnchor] = useState<HTMLElement | null>(null);

  useImperativeHandle(ref, () => ({
    openRenameTag: (tag, anchor) => setRenameTag({ tag, anchor }),
    openDeleteTag: (tag, anchor) => setDeleteTag({ tag, anchor }),
    openBatchTag: (anchor) => {
      setBatchAnchor(anchor);
      setBatchOpen(true);
    },
  }), []);

  return <>
    <LibraryRootsDialog
      open={rootsDialogOpen}
      sessionId={sessionId}
      accountKey={accountKey}
      listDirectory={listDirectory}
      libraryPort={libraryPort}
      onClose={onCloseRootsDialog}
      onConfirm={onConfirmRootsDialog}
    />
    <LibraryManageDialog
      open={manageOpen}
      roots={roots}
      locations={rootLocations}
      workCounts={workCounts}
      onClose={onCloseManage}
      onRemove={onRemoveRoot}
      onImport={onImportFromManage}
    />
    <TagRenameDialog
      open={Boolean(renameTag)}
      tag={renameTag?.tag ?? null}
      port={libraryPort}
      sessionId={sessionId}
      originElement={renameTag?.anchor ?? null}
      onClose={() => setRenameTag(null)}
      onSaved={() => { setRenameTag(null); onRenameTagSaved(); }}
    />
    <TagDeleteDialog
      open={Boolean(deleteTag)}
      tag={deleteTag?.tag ?? null}
      port={libraryPort}
      sessionId={sessionId}
      originElement={deleteTag?.anchor ?? null}
      onClose={() => setDeleteTag(null)}
      onSaved={() => { setDeleteTag(null); onDeleteTagSaved(); }}
    />
    <BatchTagDialog
      open={batchOpen}
      works={batchWorks}
      port={libraryPort}
      sessionId={sessionId}
      tagOptions={tagOptions}
      originElement={batchAnchor}
      onClose={() => setBatchOpen(false)}
      onSaved={onBatchSaved}
    />
  </>;
});
