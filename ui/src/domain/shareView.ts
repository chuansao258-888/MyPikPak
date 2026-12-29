export const OPEN_EXTERNAL_SHARE_EVENT = "mypikpak:open-external-share";
const SHARED_ENTRY_PREFIX = "shared:";

export interface ParsedSharedEntryId {
  handle: string;
  fileId: string;
}

/** LC-116: parses `shared:<handle>:<fileId>` matching Rust `SharedRef::parse`. */
export function parseSharedEntryId(entryId: string): ParsedSharedEntryId | null {
  if (!entryId.startsWith(SHARED_ENTRY_PREFIX)) return null;
  const rest = entryId.slice(SHARED_ENTRY_PREFIX.length);
  const colon = rest.indexOf(":");
  if (colon <= 0) return null;
  const handle = rest.slice(0, colon);
  const fileId = rest.slice(colon + 1);
  if (!fileId || fileId.includes(":")) return null;
  return { handle, fileId };
}

/** SHR-UI-R2: hands the share URL to the shell so the existing ExternalSharePage resolve flow opens. */
export function openShareExternally(shareUrl: string): void {
  window.dispatchEvent(new CustomEvent(OPEN_EXTERNAL_SHARE_EVENT, { detail: { shareUrl } }));
}
