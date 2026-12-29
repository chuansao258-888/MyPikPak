import type { ViewerHostAction } from "./types";

const OWN_FILE_ONLY_ACTIONS = new Set<ViewerHostAction>([
  "share",
  "star",
  "details",
  "download",
  "move",
  "copy",
  "rename",
  "trash",
  "openDefaultApp",
  "unpackTar",
]);

export interface ViewerControlPolicy {
  shared: boolean;
  showSaveShared: boolean;
  showDownloadButton: boolean;
  showExternalPlayer: boolean;
  capabilities: Partial<Record<ViewerHostAction, boolean>>;
}

/** LC-116: the single place that decides which viewer and player controls stay for a shared file. */
export function resolveViewerControls(
  shared: boolean,
  baseCapabilities?: Partial<Record<ViewerHostAction, boolean>>,
): ViewerControlPolicy {
  if (!shared) {
    return {
      shared: false,
      showSaveShared: false,
      showDownloadButton: baseCapabilities?.download !== false,
      showExternalPlayer: true,
      capabilities: baseCapabilities ?? {},
    };
  }
  const capabilities: Partial<Record<ViewerHostAction, boolean>> = { ...baseCapabilities };
  for (const action of OWN_FILE_ONLY_ACTIONS) {
    capabilities[action] = false;
  }
  capabilities.saveShared = baseCapabilities?.saveShared !== false;
  return {
    shared: true,
    showSaveShared: true,
    showDownloadButton: false,
    showExternalPlayer: false,
    capabilities,
  };
}
