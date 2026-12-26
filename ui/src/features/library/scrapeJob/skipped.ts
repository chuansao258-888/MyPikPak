const KEY = "mypikpak:library:scrape-skipped";

/** D4: works left out survive a reload of the window, for the same look-up of the same session only. */
export function readSkipped(sessionId: string, jobId: string): Set<string> {
  try {
    const saved = JSON.parse(sessionStorage.getItem(KEY) ?? "null") as { sessionId: string; jobId: string; folderIds: string[] } | null;
    return new Set(saved?.sessionId === sessionId && saved.jobId === jobId ? saved.folderIds : []);
  } catch {
    return new Set();
  }
}

export function writeSkipped(sessionId: string, jobId: string, folderIds: ReadonlySet<string>) {
  try {
    if (folderIds.size) sessionStorage.setItem(KEY, JSON.stringify({ sessionId, jobId, folderIds: [...folderIds] }));
    else sessionStorage.removeItem(KEY);
  } catch {
    /* storage may be unavailable */
  }
}
