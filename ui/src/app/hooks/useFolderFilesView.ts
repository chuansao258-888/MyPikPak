import {
  useFolderFilesViewState,
  type FolderFilesScrollPlaces,
  type TransfersFolderFilesView,
} from "../../features/transfers";

/** Kept above TransfersPage so visiting another page preserves the open folder, chip and scroll places. */
export type FolderFilesViewState = TransfersFolderFilesView;
export type { FolderFilesScrollPlaces };

export function useFolderFilesView(sessionId: string | undefined) {
  return useFolderFilesViewState(sessionId);
}
