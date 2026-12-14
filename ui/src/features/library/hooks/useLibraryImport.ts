import { useCallback } from "react";
import type { LibraryPort } from "../../../domain/library";
import { importFoldersToLibrary } from "../../../app/WorkspacePages/libraryImport";

export function useLibraryImport(port: LibraryPort, sessionId: string, onPublishFeedback: (message: string, icon?: "check" | "alert") => void) {
  return useCallback((folderIds: string[]) => importFoldersToLibrary({ libraryPort: port, sessionId, onPublishFeedback }, folderIds), [onPublishFeedback, port, sessionId]);
}
