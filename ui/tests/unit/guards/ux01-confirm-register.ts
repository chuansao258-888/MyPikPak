// UX-01 / LC-126 G1 register of every confirming surface in `ui/src/{features,app}`.
// Every `data-dialog-confirm` button, every `<ConfirmDialog>`, and every confirm
// panel (`*ConfirmPanel`) appears here exactly once with its kind:
// - "local": sends nothing (navigates, chooses, saves in memory, or closes with a sync callback)
// - "steps-aside": closes in the same frame before the port answers (proven by a G3 test)
// - "shows-answer": closed G4 list; may only shrink (growth needs GATE-WAIVER)

export type Ux01ConfirmKind = "local" | "steps-aside" | "shows-answer";
export type Ux01ConfirmElement = "data-dialog-confirm" | "ConfirmDialog" | "confirm-panel";

export interface Ux01ConfirmEntry {
  file: string;
  component: string;
  element: Ux01ConfirmElement;
  index: number;
  kind: Ux01ConfirmKind;
  owner?: string;
  reason?: string;
  test?: string;
  testFile?: string;
}

export const UX01_CONFIRM_REGISTER: readonly Ux01ConfirmEntry[] = [
  // app/
  {
    file: "app/WorkspaceDialogs.tsx",
    component: "WorkspaceDialogs",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Signing out with unknown active transfers waits for a fresh transfer count check in the dialog.",
  },
  {
    file: "app/WorkspaceDialogs.tsx",
    component: "WorkspaceDialogs",
    element: "data-dialog-confirm",
    index: 2,
    kind: "shows-answer",
    reason: "Signing out with running transfers waits for a fresh transfer count check in the dialog.",
  },
  {
    file: "app/WorkspaceDialogs.tsx",
    component: "WorkspaceDialogs",
    element: "data-dialog-confirm",
    index: 3,
    kind: "shows-answer",
    reason: "Closing the window with running transfers waits for a fresh transfer count check in the dialog.",
  },

  // features/account/
  {
    file: "features/account/dialogs/QuotaDialog.tsx",
    component: "QuotaDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Navigates to the duplicates view; sends no request.",
  },

  // features/archive/
  {
    file: "features/archive/components/ArchiveConfirmPanel.tsx",
    component: "ArchiveConfirmPanel",
    element: "confirm-panel",
    index: 1,
    kind: "steps-aside",
    owner: "ArchivePreviewPage",
    test: "lc125_archive_extract_steps_aside",
    testFile: "tests/unit/lc125-archive.test.tsx",
  },
  {
    file: "features/archive/dialogs/ArchivePasswordDialog.tsx",
    component: "ArchivePasswordDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Archive password verification shows the wrong-password answer inside the dialog.",
  },

  // features/batch-rename/
  {
    file: "features/batch-rename/BatchRenameDialog.tsx",
    component: "FailedView",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Switches immediately to the live rename progress view with a stop button.",
  },
  {
    file: "features/batch-rename/BatchRenameDialog.tsx",
    component: "DraftView",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "The dialog computes and shows the new names; the button is off until they are there.",
  },

  // features/clipboard/
  {
    file: "features/clipboard/components/ClipboardMagnetDialog.tsx",
    component: "ClipboardMagnetDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Reconcile hands the check to the owner without starting a new save or waiting in the dialog.",
  },
  {
    file: "features/clipboard/components/ClipboardMagnetDialog.tsx",
    component: "ClipboardMagnetDialog",
    element: "data-dialog-confirm",
    index: 2,
    kind: "steps-aside",
    owner: "useRunningSaves",
    test: "lc124_magnet_retry_steps_aside",
    testFile: "tests/unit/use-running-saves.test.tsx",
  },
  {
    file: "features/clipboard/components/ClipboardMagnetDialog.tsx",
    component: "ClipboardMagnetDialog",
    element: "data-dialog-confirm",
    index: 3,
    kind: "steps-aside",
    owner: "useRunningSaves",
    test: "lc124_magnet_add_steps_aside",
    testFile: "tests/unit/use-running-saves.test.tsx",
  },
  {
    file: "features/clipboard/components/ClipboardShareCard.tsx",
    component: "ClipboardShareCard",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Re-reads the share metadata in place after an open failure; starts no save.",
  },
  {
    file: "features/clipboard/components/ClipboardShareCard.tsx",
    component: "ClipboardShareCard",
    element: "data-dialog-confirm",
    index: 2,
    kind: "local",
    reason: "Partial, unknown or move-failed phase button only opens the folder.",
  },
  {
    file: "features/clipboard/components/ClipboardShareCard.tsx",
    component: "ClipboardShareCard",
    element: "data-dialog-confirm",
    index: 3,
    kind: "steps-aside",
    owner: "useRunningSaves",
    test: "lc124_share_retry_steps_aside",
    testFile: "tests/unit/use-running-saves.test.tsx",
  },
  {
    file: "features/clipboard/components/ClipboardShareCard.tsx",
    component: "ClipboardShareCard",
    element: "data-dialog-confirm",
    index: 4,
    kind: "steps-aside",
    owner: "useRunningSaves",
    test: "lc124_share_save_steps_aside",
    testFile: "tests/unit/use-running-saves.test.tsx",
  },

  // features/cloud-downloads/
  {
    file: "features/cloud-downloads/CloudTasksPage.tsx",
    component: "CloudTasksPage",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "CloudTasksPage",
    test: "lc126_cloud_task_remove_steps_aside",
    testFile: "tests/unit/cloud-tasks-polling-remove.test.tsx",
  },
  {
    file: "features/cloud-downloads/dialogs/CloudCreateDialog.tsx",
    component: "CloudCreateDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "useRunningSaves",
    test: "lc124_cloud_create_steps_aside",
    testFile: "tests/unit/use-running-saves.test.tsx",
  },

  // features/collections/
  {
    file: "features/collections/components/CollectionDeleteDialog.tsx",
    component: "CollectionDeleteDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "useCollectionDeletion",
    test: "lc128_collection_delete_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/collections/components/CollectionMoveDialog.tsx",
    component: "CollectionMoveDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "CollectionTree",
    test: "lc128_collection_move_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/collections/components/CollectionPickerDialog.tsx",
    component: "CollectionPickerDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "CollectionPickerHost",
    test: "lc125_collection_picker_steps_aside",
    testFile: "tests/unit/lc125-collections.test.tsx",
  },
  {
    file: "features/collections/components/CollectionTrashDialog.tsx",
    component: "CollectionTrashDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "CollectionsPage",
    test: "lc128_collection_trash_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },

  // features/duplicates/
  {
    file: "features/duplicates/components/CleanupDialog.tsx",
    component: "CleanupDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "DuplicatesView",
    test: "lc128_cleanup_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/duplicates/components/KeepRulesDialog.tsx",
    component: "KeepRulesDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Saves draft rules in memory immediately and closes; background write runs outside.",
  },

  // features/files/
  {
    file: "features/files/dialogs/NameDialog.tsx",
    component: "NameDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "useNameDialog",
    test: "lc128_name_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/files/dialogs/TarPackDialog.tsx",
    component: "TarPackDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "FilesPage",
    test: "lc125_tar_steps_aside",
    testFile: "tests/unit/lc125-tar.test.tsx",
  },

  // features/floating-bubble/
  {
    file: "features/floating-bubble/components/BubbleConfirm.tsx",
    component: "BubbleConfirm",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "FloatingBubble",
    test: "lc128_bubble_confirm_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },

  // features/history/
  {
    file: "features/history/dialogs/HistoryClearDialog.tsx",
    component: "HistoryClearDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "HistoryPage",
    test: "lc128_history_clear_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/history/dialogs/HistoryDeleteDialog.tsx",
    component: "HistoryDeleteDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "HistoryPage",
    test: "lc128_history_delete_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },

  // features/library/
  {
    file: "features/library/components/CandidateDialog.tsx",
    component: "CandidateDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Selects a candidate in local lookup state; sends no request.",
  },
  {
    file: "features/library/components/LibraryRootsDialog.tsx",
    component: "LibraryRootsDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Hands the selected root folder ids back to the caller.",
  },
  {
    file: "features/library/components/ScrapeOptionsDialog.tsx",
    component: "ScrapeOptionsDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "useScrapeJob",
    test: "lc146_scrape_options_dialog_steps_aside",
    testFile: "tests/unit/lc146-scrape-options.test.tsx",
  },
  {
    file: "features/library/components/ScrapeStopDialog.tsx",
    component: "ScrapeStopDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "local",
    reason: "Confirms stopping/discarding the local lookup state.",
  },
  {
    file: "features/library/components/TagDialogs.tsx",
    component: "TagRenameDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "LibraryDialogs",
    test: "lc125_tag_rename_steps_aside",
    testFile: "tests/unit/lc125-tags.test.tsx",
  },
  {
    file: "features/library/components/TagDialogs.tsx",
    component: "TagDeleteDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "LibraryDialogs",
    test: "lc125_tag_delete_steps_aside",
    testFile: "tests/unit/lc125-tags.test.tsx",
  },
  {
    file: "features/library/components/TagDialogs.tsx",
    component: "BatchTagDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Editor (not a confirming dialog): stays open and queues tag edits locally without locking input or buttons.",
  },
  {
    file: "features/library/organize/OrganizeDialog.tsx",
    component: "OrganizeDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "useOrganize",
    test: "lc128_organize_dialog_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/library/organize/OrganizeFlow.tsx",
    component: "OrganizeFlow",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Hands selected source folders to the organize plan view.",
  },

  // features/player/
  {
    file: "features/player/components/PlayerOverlays.tsx",
    component: "PlayerOverlays",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Chooses an external player and closes synchronously.",
  },
  {
    file: "features/player/subtitleAi/SubtitleAiDownloadDialog.tsx",
    component: "SubtitleAiDownloadDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "PlayerPage",
    test: "sai_r2_download_dialog_steps_aside",
    testFile: "tests/unit/sai-player-dialog.test.tsx",
  },

  // features/search/
  {
    file: "features/search/components/SearchOverlay.tsx",
    component: "SearchOverlay",
    element: "ConfirmDialog",
    index: 1,
    kind: "local",
    reason: "Clears local search history and closes immediately.",
  },
  {
    file: "features/search/dialogs/ShareCodeDialog.tsx",
    component: "ShareCodeDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Opening a share by code and passcode shows validation/password errors inside the dialog.",
  },

  // features/settings/
  {
    file: "features/settings/sections/AboutSection.tsx",
    component: "AboutSection",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Clearing the local cache waits for completion inside the confirmation dialog.",
  },

  // features/settings/
  {
    file: "features/settings/SettingsModal.tsx",
    component: "SettingsModal",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "useSettings",
    test: "sai_r13_delete_steps_aside",
    testFile: "tests/unit/sai-settings.test.tsx",
  },

  // features/shares/
  {
    file: "features/shares/SharesPage.tsx",
    component: "SharesPage",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "SharesPage",
    test: "lc128_shares_revoke_steps_aside",
    testFile: "tests/unit/lc128-steps-aside.test.tsx",
  },
  {
    file: "features/shares/dialogs/ShareCreateDialog.tsx",
    component: "ShareCreateDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Copies the newly created share link inside the result dialog.",
  },
  {
    file: "features/shares/dialogs/ShareCreateDialog.tsx",
    component: "ShareCreateDialog",
    element: "data-dialog-confirm",
    index: 2,
    kind: "shows-answer",
    reason: "Creating a new share shows the generated link and passcode inside the dialog.",
  },
  {
    file: "features/shares/dialogs/ShareDetailDialog.tsx",
    component: "ShareDetailDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "shows-answer",
    reason: "Share details dialog shows and copies the link/passcode answer in place.",
  },

  // features/transfers/
  {
    file: "features/transfers/dialogs/DownloadConfirmDialog.tsx",
    component: "DownloadConfirmDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Hands destination choice to onStartDownload and closes synchronously.",
  },
  {
    file: "features/transfers/dialogs/TransferDeleteDialog.tsx",
    component: "TransferDeleteDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "TransfersPage",
    test: "lc126_transfer_delete_steps_aside",
    testFile: "tests/unit/transfers-controls-remove.test.tsx",
  },

  // features/trash/
  {
    file: "features/trash/dialogs/TrashConfirmDialog.tsx",
    component: "TrashConfirmDialog",
    element: "ConfirmDialog",
    index: 1,
    kind: "steps-aside",
    owner: "TrashPage",
    test: "lc126_trash_confirm_steps_aside",
    testFile: "tests/unit/trash-optimistic.test.tsx",
  },

  // features/uploads/
  {
    file: "features/uploads/dialogs/UploadConfirmDialog.tsx",
    component: "UploadConfirmDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "steps-aside",
    owner: "useUploadFlow",
    test: "lc125_upload_steps_aside",
    testFile: "tests/unit/lc125-upload.test.tsx",
  },
  {
    file: "features/uploads/dialogs/UploadConflictDialog.tsx",
    component: "UploadConflictDialog",
    element: "data-dialog-confirm",
    index: 1,
    kind: "local",
    reason: "Answers the same-name conflict choice and closes.",
  },
];
