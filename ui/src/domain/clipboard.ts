/** LC-115: memory-only share hit reference (no raw share code or passcode). */
export interface ClipPopupShare {
  grantId: string;
  hasPasscode: boolean;
}

/** LC-115: result of `clip_share_open`. */
export type ClipShareOpenResult =
  | { status: "ok"; title: string | null; itemCount: number; sizeBytes: number | null }
  | { status: "passcode_required" }
  | { status: "unavailable"; reason: "expired" | "revoked" | "not_found" };

/** LC-115 / LC-117: result of `clip_share_save`. */
export interface ClipShareSaveResult {
  savedCount: number;
  failedCount?: number;
  unknownCount?: number;
  firstFailureCode?: string | null;
  targetPathLabel: string;
  landedFolder: { id: string | null; name: string } | null;
  moveFailed: boolean;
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

/** CLD-POP / LC-115: the payload a popup window reads for itself. */
export interface ClipPopupPayload {
  sessionId: string;
  summary: boolean;
  items: ClipPopupItem[];
  share?: ClipPopupShare | null;
}

/** LC-115: default share landing folder name (official client root folder). */
export const PACK_FROM_SHARED_NAME = "Pack From Shared";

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

const DEFAULT_PASSCODE_LABELS = ["passcode", "password"];

function isShareHost(host: string): boolean {
  const lowered = host.toLowerCase();
  const base = lowered.replace(/^(www|dev|stg)\./, "");
  return /^mypikpak\.[a-z]+$/.test(base);
}

function isPasscode(value: string): boolean {
  return /^[a-z0-9]{4,10}$/i.test(value);
}

function extractShareUrlFromText(text: string): string | null {
  const matches = text.match(/https:\/\/[^\s<>"'()]+/gi);
  if (!matches) return null;
  for (const raw of matches) {
    const withoutScheme = raw.slice("https://".length);
    const slash = withoutScheme.indexOf("/");
    if (slash < 0) continue;
    const host = withoutScheme.slice(0, slash);
    if (!host || host.includes("@") || host.includes(":") || !isShareHost(host)) continue;
    const path = withoutScheme.slice(slash);
    if (!path.startsWith("/s/")) continue;
    const rawCode = (path.slice(3).split(/[/?#]/)[0] ?? "").replace(/[.,;:!?：]+$/, "");
    if (/^[a-z0-9_-]{1,128}$/i.test(rawCode)) {
      return `https://${host.toLowerCase()}/s/${rawCode}`;
    }
  }
  return null;
}

function extractPasscodeFromText(text: string, extraLabels: readonly string[]): string | null {
  const lowered = text.toLowerCase();
  const labels = [...extraLabels, ...DEFAULT_PASSCODE_LABELS];
  for (const label of labels) {
    const isAscii = /^[a-z]+$/.test(label);
    const haystack = isAscii ? lowered : text;
    let from = 0;
    while (from < haystack.length) {
      const idx = haystack.indexOf(label, from);
      if (idx < 0) break;
      from = idx + label.length;
      const after = text.slice(from);
      const match = /^[\s:：=\u3000]*([a-z0-9]+)/i.exec(after);
      if (match?.[1] && isPasscode(match[1])) return match[1];
    }
  }
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed.includes("https://") && !trimmed.includes("/") && isPasscode(trimmed)) {
      return trimmed;
    }
  }
  return null;
}

/**
 * LC-115 R5: parse a pasted share link (with optional surrounding text and
 * passcode) into `{ code, passcode }`. Returns `null` when the text does not
 * contain a whitelisted PikPak share link.
 */
export function parseSharePaste(
  text: string,
  passcodeLabels: readonly string[] = [],
): { code: string; passcode: string | null } | null {
  const url = extractShareUrlFromText(text);
  if (!url) return null;
  const code = shareCodeFromMatchedUrl(url);
  if (!code) return null;
  return { code, passcode: extractPasscodeFromText(text, passcodeLabels) };
}

/** LC-124 R6: save order handed from a popup window to the workspace. */
export type ClipPopupSaveOrder =
  | {
      kind: "links";
      sessionId: string;
      items: ClipboardMagnetHit[];
      targetFolderId: string | null;
      targetFolderName: string;
    }
  | {
      kind: "share";
      sessionId: string;
      share: ClipPopupShare;
      title: string | null;
      itemCount: number | null;
      sizeBytes: number | null;
      passcode: string | null;
      targetFolderId: string | null;
      targetFolderName: string;
      stayInShared: boolean;
    };

/** LC-124 R6: input of `clip_popup_hand_over`. */
export interface ClipPopupHandOverInput {
  expectedSessionId: string;
  targetFolderId: string | null;
  targetFolderName: string;
  passcode?: string | null;
  stayInShared?: boolean;
  title?: string | null;
  itemCount?: number | null;
  sizeBytes?: number | null;
  grantIds?: string[] | null;
}

/** Dedupe key for a focus-read share hit grant. */
export function shareHitKey(hit: ClipPopupShare): string {
  return hit.grantId;
}
