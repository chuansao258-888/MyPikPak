import { loadLibraryPage, loadScrapePage } from "../../features/library";
import { createPreloadableModule, preloadableLazy } from "./preloadable";

// PERF-R9-02 / FE-P2-04: keep FilesPage eager for instant first paint; lazy-load
// secondary routes and dialogs so their chunks stay out of the first-paint graph.
const collectionsModule = createPreloadableModule(() => import("../../features/collections"));
const libraryModule = createPreloadableModule(loadLibraryPage);
const scrapeModule = createPreloadableModule(loadScrapePage);
const historyModule = createPreloadableModule(() => import("../../features/history"));
const trashModule = createPreloadableModule(() => import("../../features/trash"));
const archiveModule = createPreloadableModule(() => import("../../features/archive"));
const cloudDownloadsModule = createPreloadableModule(() => import("../../features/cloud-downloads"));
const sharesModule = createPreloadableModule(() => import("../../features/shares"));
const transfersModule = createPreloadableModule(() => import("../../features/transfers"));
const batchRenameModule = createPreloadableModule(() => import("../../features/batch-rename"));

export const loadCollections = collectionsModule.load;
export const loadHistory = historyModule.load;
export const loadTrash = trashModule.load;
export const loadArchive = archiveModule.load;
export const loadCloudDownloads = cloudDownloadsModule.load;
export const loadShares = sharesModule.load;
export const loadTransfers = transfersModule.load;
export const loadBatchRename = batchRenameModule.load;
export const loadScrape = scrapeModule.load;

export function isPageModuleResolved(page: "transfers" | "trash" | "shares" | "history" | "archive" | "library") {
  switch (page) {
    case "transfers": return transfersModule.getResolved() !== undefined;
    case "trash": return trashModule.getResolved() !== undefined;
    case "shares": return sharesModule.getResolved() !== undefined;
    case "history": return historyModule.getResolved() !== undefined;
    case "archive": return archiveModule.getResolved() !== undefined;
    case "library": return libraryModule.getResolved() !== undefined;
  }
}

export const CollectionsPage = preloadableLazy(collectionsModule, (m) => m.CollectionsPage);
export const LibraryPage = preloadableLazy(libraryModule, (m) => m.LibraryPage);
export const ScrapePage = preloadableLazy(scrapeModule, (m) => m.ScrapePage);
export const HistoryPage = preloadableLazy(historyModule, (m) => m.HistoryPage);
export const TrashPage = preloadableLazy(trashModule, (m) => m.TrashPage);
export const ArchivePreviewPage = preloadableLazy(archiveModule, (m) => m.ArchivePreviewPage);
export const CloudTasksPage = preloadableLazy(cloudDownloadsModule, (m) => m.CloudTasksPage);
export const SharesPage = preloadableLazy(sharesModule, (m) => m.SharesPage);
export const TransfersPage = preloadableLazy(transfersModule, (m) => m.TransfersPage);
export const DownloadConfirmDialog = preloadableLazy(transfersModule, (m) => m.DownloadConfirmDialog);
export const BatchRenameDialog = preloadableLazy(batchRenameModule, (m) => m.BatchRenameDialog);
export const ProgressView = preloadableLazy(batchRenameModule, (m) => m.ProgressView);
