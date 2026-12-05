import { lazy } from "react";

// PERF-R9-02: keep FilesPage eager for instant first paint; lazy-load secondary routes.
export const loadCollections = () => import("../../features/collections");
export const loadHistory = () => import("../../features/history");
export const loadTrash = () => import("../../features/trash");

export const CollectionsPage = lazy(() => loadCollections().then((m) => ({ default: m.CollectionsPage })));
export const HistoryPage = lazy(() => loadHistory().then((m) => ({ default: m.HistoryPage })));
export const TrashPage = lazy(() => loadTrash().then((m) => ({ default: m.TrashPage })));
