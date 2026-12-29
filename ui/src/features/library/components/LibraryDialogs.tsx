import { forwardRef, useImperativeHandle, useState } from "react";
import type { ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import type { LibraryEntity, LibraryFacetValue, LibraryPort, LibraryRoot, LibraryTagMerge } from "../../../domain/library";
import { useStepAsideNotice, type StepAsidePublish } from "../../../components/feedback/useStepAsideNotice";
import { LibraryManageDialog } from "./LibraryManageDialog";
import { LibraryRootsDialog } from "./LibraryRootsDialog";
import {
  BatchTagDialog,
  TagDeleteDialog,
  TagRenameDialog,
  runTagDelete,
  runTagRename,
  type BatchTagWork,
  type TagDeleteSubmission,
  type TagRenameSubmission,
} from "./TagDialogs";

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
  onRenameTagSaved: (savedName?: string, entityId?: number) => void;
  onDeleteTagSaved: () => void;
  onOptimisticRenameTag?: (entityId: number, name: string) => void;
  onRollbackRenameTag?: (entityId: number, attemptedName: string, oldName: string) => void;
  onOptimisticDeleteTag?: (entityId: number) => void;
  onRollbackDeleteTag?: (tag: LibraryEntity) => void;
  knownTags?: ReadonlyArray<LibraryEntity>;
  onPublishFeedback?: StepAsidePublish;
  batchWorks: BatchTagWork[];
  tagOptions: LibraryFacetValue[];
  onBatchSaved: () => void;
}

interface RenameState {
  tag: LibraryEntity;
  anchor: HTMLElement | null;
  initialName?: string;
  initialError?: string;
  initialMerge?: LibraryTagMerge | null;
}

interface DeleteState {
  tag: LibraryEntity;
  anchor: HTMLElement | null;
  initialError?: string;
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
  onOptimisticRenameTag,
  onRollbackRenameTag,
  onOptimisticDeleteTag,
  onRollbackDeleteTag,
  knownTags,
  onPublishFeedback,
  batchWorks,
  tagOptions,
  onBatchSaved,
}, ref) {
  const [renameTag, setRenameTag] = useState<RenameState | null>(null);
  const [deleteTag, setDeleteTag] = useState<DeleteState | null>(null);
  const [batchOpen, setBatchOpen] = useState(false);
  const [batchAnchor, setBatchAnchor] = useState<HTMLElement | null>(null);
  const notices = useStepAsideNotice({ publishFeedback: onPublishFeedback, sessionId });

  useImperativeHandle(ref, () => ({
    openRenameTag: (tag, anchor) => setRenameTag({ tag, anchor }),
    openDeleteTag: (tag, anchor) => setDeleteTag({ tag, anchor }),
    openBatchTag: (anchor) => {
      setBatchAnchor(anchor);
      setBatchOpen(true);
    },
  }), []);

  const handleRenameSubmit = (submission: TagRenameSubmission) => {
    void runTagRename({
      port: libraryPort,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onOptimisticRename: onOptimisticRenameTag,
      onRollbackRename: onRollbackRenameTag,
      onSaved: (_affected, savedName, entityId) => onRenameTagSaved(savedName, entityId),
      onViewFailure: (tag, typedName, errorMessage) => {
        setRenameTag({ tag, anchor: null, initialName: typedName, initialError: errorMessage });
      },
      onMergeRequired: (tag, typedName, merge) => {
        setRenameTag({ tag, anchor: null, initialName: typedName, initialMerge: merge });
      },
    });
  };

  const handleDeleteSubmit = (submission: TagDeleteSubmission) => {
    void runTagDelete({
      port: libraryPort,
      submission,
      notices,
      isCurrentSession: notices.isCurrentSession,
      onOptimisticDelete: onOptimisticDeleteTag,
      onRollbackDelete: onRollbackDeleteTag,
      onSaved: () => onDeleteTagSaved(),
      onViewFailure: (tag, errorMessage) => {
        setDeleteTag({ tag, anchor: null, initialError: errorMessage });
      },
    });
  };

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
      knownTags={knownTags}
      initialName={renameTag?.initialName}
      initialError={renameTag?.initialError}
      initialMerge={renameTag?.initialMerge}
      onClose={() => setRenameTag(null)}
      onSaved={() => onRenameTagSaved()}
      onSubmit={handleRenameSubmit}
    />
    <TagDeleteDialog
      open={Boolean(deleteTag)}
      tag={deleteTag?.tag ?? null}
      port={libraryPort}
      sessionId={sessionId}
      originElement={deleteTag?.anchor ?? null}
      initialError={deleteTag?.initialError}
      onClose={() => setDeleteTag(null)}
      onSaved={() => onDeleteTagSaved()}
      onSubmit={handleDeleteSubmit}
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
