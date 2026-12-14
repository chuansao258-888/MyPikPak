import { Button, InlineNotice } from "../../../components";
import type { LibraryImportState } from "../../../app/WorkspacePages/libraryImportStatus";
import { zhCN } from "../../../locales/zh-CN";

export function LibraryImportStatus({ state, onRetry }: { state: LibraryImportState; onRetry: () => void }) {
  if (state === "indexing") return <InlineNotice message={zhCN.library.indexing} />;
  if (state === "failed") return <InlineNotice tone="error" message={zhCN.library.importFailed} action={<Button onClick={onRetry}>{zhCN.library.retry}</Button>} />;
  return null;
}
