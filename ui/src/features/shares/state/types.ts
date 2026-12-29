import type { BatchItemResult, DriveListFoldersInput, DrivePortError, ReconcileResult } from "../../files";

export type SharePresetDays = "seven" | "fourteen" | "thirty";
export interface CalendarDate { year: number; month: number; day: number }
export type ShareExpiration =
  | { kind: "forever" }
  | { kind: "preset"; days: SharePresetDays }
  | { kind: "custom"; date: CalendarDate };
export type ShareStatus =
  | "active"
  | "expired"
  | "deleted"
  | "revoked"
  | "auditing"
  | "sensitiveResource"
  | "sensitiveWord"
  | "maxRestoreCount"
  | "notFound"
  | "prohibited";
export type ShareFilter = "all" | "active" | "expired";

export interface ShareRecord {
  id: string;
  name: string;
  status: ShareStatus;
  expirationDisplayLabel: string | null;
  /** FB-13 sanitized server share_status_text when present. */
  statusLabel?: string | null;
  createdAt: string | null;
  modifiedAt: string | null;
  sizeBytes: number | null;
  viewCount: number | null;
  saveCount: number | null;
  followerCount: number | null;
  fileCount: number | null;
  /** SHR-03 file_kind; null keeps the name/count inference. */
  entryKind: "file" | "folder" | null;
}

export interface ShareDetail {
  record: ShareRecord;
  shareUrl: string;
  passcode: string | null;
}

export interface LandedFolder {
  id: string | null;
  name: string;
}

export interface ShareSaved {
  results: BatchItemResult[];
  savedCount: number;
  targetPathLabel: string;
  createdIds: string[];
  landedFolder: LandedFolder | null;
  moveFailed: boolean;
}

interface SessionInput { expectedSessionId: string }
interface WriteInput extends SessionInput { requestId: string }
interface ResolveInput extends SessionInput { shareCode: string; passcode?: string | null }

export interface SharePage {
  items: ShareRecord[];
  nextCursor: string | null;
  counts: Record<ShareFilter, number> | null;
}

export interface SharedFile {
  id: string;
  name: string;
  kind: "folder" | "file";
  category?: "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";
  sizeBytes: number | null;
  modifiedAt?: string | null;
  starred?: boolean;
  width?: number | null;
  height?: number | null;
}

export interface SharedFolderPage {
  items: SharedFile[];
  nextCursor: string | null;
}

export type ResolveShare =
  | { status: "ok"; shareCode?: string; snapshot: { handle?: string | null; titleLabel: string | null; items: SharedFile[] } }
  | { status: "passcode_required"; shareCode?: string }
  | { status: "unavailable"; shareCode?: string; reason: "expired" | "revoked" | "not_found" };

export interface SharePort {
  create?(input: WriteInput & { entryIds: string[]; expiration: ShareExpiration; requirePassword: boolean }): Promise<ShareDetail & { clipboardCopied: boolean }>;
  copyLink(input: SessionInput & { shareUrl: string; passcode?: string | null }): Promise<{ copied: boolean }>;
  list?(input: SessionInput & { statusFilter: ShareFilter; sortKey?: "created" | "modified"; cursor?: string | null }): Promise<SharePage>;
  /** STU-B04: persisted first page painted before the silent server refresh. */
  loadSnapshot?(input: SessionInput & { statusFilter: ShareFilter; sortKey?: "created" | "modified" }): Promise<SharePage | null>;
  get?(input: SessionInput & { shareId: string }): Promise<ShareDetail>;
  update?(input: WriteInput & { shareId: string; expiration: ShareExpiration }): Promise<{ record: ShareRecord }>;
  issueConfirmation?(input: SessionInput & { shareIds: string[] }): Promise<{ confirmationToken: string; shareIds: string[] }>;
  revoke?(input: SessionInput & { confirmationToken: string }): Promise<{ results: BatchItemResult[] }>;
  reconcile(input: SessionInput & { mutationReceiptId: string }): Promise<ReconcileResult>;
  resolve?(input: ResolveInput): Promise<ResolveShare>;
  browse?(input: SessionInput & { handle: string; parentId?: string | null; cursor?: string | null }): Promise<SharedFolderPage>;
  save?(input: ResolveInput & WriteInput & { itemIds: string[]; itemNames?: string[] | null; targetFolderId: string | null; stayInShared?: boolean }): Promise<ShareSaved>;
}

export type ShareFolderList = (input: DriveListFoldersInput) => Promise<{
  items: { id: string; name: string }[]; nextCursor: string | null;
}>;
export type SessionChanged = (error: DrivePortError, sessionId: string) => void;
