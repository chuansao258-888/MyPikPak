/** CLIP-1: pure helpers for the clipboard share-link prompt. */

export interface ClipboardShareHit {
  url: string;
  passcode: string | null;
}

/**
 * CLIP-2 / MAG-1: a detected magnet link, already converted into a one-shot
 * cloud grant. The raw `magnet:` URI never reaches the UI: `grantId` is what
 * CloudCreateDialog submits and `fingerprint` is the dedupe key.
 */
export interface ClipboardMagnetHit {
  kind: "magnet" | "ed2k" | "thunder" | "ftp";
  grantId: string;
  fingerprint: string;
  displayName: string;
}

/** CLD-POP: one link shown in an independent popup window (grant id only). */
export type ClipPopupItem = ClipboardMagnetHit;

/** CLD-POP: the payload a popup window reads for itself. */
export interface ClipPopupPayload {
  sessionId: string;
  summary: boolean;
  items: ClipPopupItem[];
}

/**
 * R-CLD3: the create line kind a detected link maps to — magnet keeps its
 * kind, every other link (ed2k/thunder/ftp) is submitted as `"url"`.
 */
export function clipPopupCreateKind(kind: ClipboardMagnetHit["kind"]): "magnet" | "url" {
  return kind === "magnet" ? "magnet" : "url";
}

/**
 * Share code of an already-whitelisted `https://…/s/<code>` url (the desktop
 * command only returns normalized whitelisted links). `null` is a contract
 * violation, never a guess.
 */
export function shareCodeFromMatchedUrl(url: string): string | null {
  const pathStart = url.indexOf("/", url.indexOf("//") + 2);
  if (pathStart < 0) return null;
  const path = url.slice(pathStart);
  if (!path.startsWith("/s/")) return null;
  const code = path.slice(3).split(/[/?#]/)[0] ?? "";
  return code.length > 0 ? code : null;
}

/** Dedupe key: identical content is never re-prompted after ignore/show. */
export function shareHitKey(hit: ClipboardShareHit): string {
  return `${hit.url}\u0000${hit.passcode ?? ""}`;
}

/** Toast text never exposes the passcode in plaintext (CLIP-1d). */
export function shareHitLabel(hit: ClipboardShareHit, passcodeLabel: string): string {
  const tail = hit.url.replace(/^https:\/\//, "");
  const short = tail.length > 32 ? `${tail.slice(0, 32)}…` : tail;
  return hit.passcode ? `${short} · ${passcodeLabel}` : short;
}
