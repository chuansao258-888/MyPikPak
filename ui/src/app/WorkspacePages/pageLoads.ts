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
const settingsModule = createPreloadableModule(() => import("../../features/settings"));
const uploadsModule = createPreloadableModule(() => import("../../features/uploads"));

/** Everything above, loaded while the app is idle, so that the first visit looks like every other one. */
const surfaceModules = [
  collectionsModule, libraryModule, scrapeModule, historyModule, trashModule, archiveModule,
  cloudDownloadsModule, sharesModule, transfersModule, batchRenameModule, settingsModule, uploadsModule,
];

export function preloadSurfaces(): void {
  for (const module of surfaceModules) void module.load().catch(() => undefined);
}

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
// LC-127: a loaded dialog opens in the frame of the press. Plain `lazy` held its first opening back for 300 ms.
export const CloudCreateDialog = preloadableLazy(cloudDownloadsModule, (m) => m.CloudCreateDialog);
export const CollectionPickerDialog = preloadableLazy(collectionsModule, (m) => m.CollectionPickerDialog);
export const SettingsModal = preloadableLazy(settingsModule, (m) => m.SettingsModal);
export const UploadConfirmDialog = preloadableLazy(uploadsModule, (m) => m.UploadConfirmDialog);
export const ProgressView = preloadableLazy(batchRenameModule, (m) => m.ProgressView);
