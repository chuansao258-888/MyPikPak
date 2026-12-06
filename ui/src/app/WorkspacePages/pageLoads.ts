import { lazy } from "react";

// PERF-R9-02 / FE-P2-04: keep FilesPage eager for instant first paint; lazy-load
// secondary routes and dialogs so their chunks stay out of the first-paint graph.
export const loadCollections = () => import("../../features/collections");
export const loadHistory = () => import("../../features/history");
export const loadTrash = () => import("../../features/trash");
export const loadArchive = () => import("../../features/archive");
export const loadCloudDownloads = () => import("../../features/cloud-downloads");
export const loadShares = () => import("../../features/shares");
export const loadTransfers = () => import("../../features/transfers");
export const loadBatchRename = () => import("../../features/batch-rename");

export const CollectionsPage = lazy(() => loadCollections().then((m) => ({ default: m.CollectionsPage })));
export const HistoryPage = lazy(() => loadHistory().then((m) => ({ default: m.HistoryPage })));
export const TrashPage = lazy(() => loadTrash().then((m) => ({ default: m.TrashPage })));
export const ArchivePreviewPage = lazy(() => loadArchive().then((m) => ({ default: m.ArchivePreviewPage })));
export const CloudTasksPage = lazy(() => loadCloudDownloads().then((m) => ({ default: m.CloudTasksPage })));
export const SharesPage = lazy(() => loadShares().then((m) => ({ default: m.SharesPage })));
export const TransfersPage = lazy(() => loadTransfers().then((m) => ({ default: m.TransfersPage })));
export const DownloadConfirmDialog = lazy(() => loadTransfers().then((m) => ({ default: m.DownloadConfirmDialog })));
export const BatchRenameDialog = lazy(() => loadBatchRename().then((m) => ({ default: m.BatchRenameDialog })));
export const ProgressView = lazy(() => loadBatchRename().then((m) => ({ default: m.ProgressView })));