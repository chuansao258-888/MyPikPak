import { getCurrentWindow } from "@tauri-apps/api/window";

export async function minimizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().minimize();
}

export async function toggleMaximizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().toggleMaximize();
}
