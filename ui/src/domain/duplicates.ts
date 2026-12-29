import type { KeepRule } from "./keepRules";

export type DuplicateScope =
  | { kind: "all" }
  | { kind: "folder"; id: string; recursive: boolean }
  | { kind: "entries"; ids: string[] };
export type DuplicateCategory = "video" | "image" | "audio" | "doc" | "archive" | "other";

export interface DuplicateEntry {
  id: string;
  parentId: string | null;
  name: string;
  parentPath: string;
  modifiedAt: string | null;
  createdAt: string | null;
  starred: boolean;
  inCollections: number;
}

export interface DuplicateFolder {
  id: string;
  parentId: string | null;
  isWork: boolean;
  singleFile: boolean;
}

export interface DuplicateGroup {
  contentHash: string;
  sizeBytes: number;
  entries: DuplicateEntry[];
}

export interface DuplicatesResult {
  generation: number | null;
  coverage: { files: number; filesWithHash: number; building: boolean };
  groups: DuplicateGroup[];
  folders?: DuplicateFolder[];
}

export interface DuplicateVerification {
  entryId: string;
  exists: boolean;
  trashed: boolean;
  /** CTL-7: the provider could not confirm this entry; cleanup must skip it. */
  unverified: boolean;
  contentHash: string | null;
  sizeBytes: number | null;
}

export interface DuplicatesPort {
  find(input: { expectedSessionId: string; searchId?: string; scope: DuplicateScope; categories?: DuplicateCategory[]; minSizeBytes: number }): Promise<DuplicatesResult>;
  cancel?(input: { expectedSessionId: string; searchId: string }): Promise<null>;
  verify(input: { expectedSessionId: string; entryIds: string[] }): Promise<DuplicateVerification[]>;
  keepRules(input: { expectedSessionId: string }): Promise<KeepRule[]>;
  setKeepRules(input: { expectedSessionId: string; rules: KeepRule[] }): Promise<KeepRule[]>;
  entryMemberships(input: { expectedSessionId: string; entryIds: string[] }): Promise<{ entryId: string; collectionIds: string[] }[]>;
  listCollectionIds(input: { expectedSessionId: string }): Promise<string[]>;
  setMemberships(input: { expectedSessionId: string; entryIds: string[]; addCollectionIds: string[]; removeCollectionIds: string[] }): Promise<null>;
  moveToTrash(input: { expectedSessionId: string; entryIds: string[]; requestId: string }): Promise<{ entryId: string; name: string; outcome: "succeeded" | "failed" | "unknown"; operationId?: string | null }[]>;
  restore(input: { expectedSessionId: string; entryIds: string[]; requestId: string }): Promise<
    | { status: "restored"; results: { entryId: string; outcome: "succeeded" | "failed" | "unknown"; operationId?: string | null }[] }
    | { status: "original_parent_missing"; missingEntryIds: string[] }
  >;
  reconcileMutation(input: { expectedSessionId: string; mutationReceiptId: string }): Promise<unknown>;
}
