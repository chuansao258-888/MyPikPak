/** NAM-2: exact-name lookup in one folder, shared by the name card, uploads and search. */
export type NamesTakenLookup = (
  input: NamesTakenInput,
) => Promise<NamesTakenResult>;

export interface NamesTakenInput {
  expectedSessionId: string;
  parentId: string | null;
  renameEntryId: string | null;
  items: NamesTakenItem[];
}

export interface NamesTakenItem {
  name: string;
  kind: "file" | "folder";
}

export interface NamesTakenResult {
  parentId: string | null;
  items: NamesTakenEntry[];
}

export interface NamesTakenEntry {
  taken: boolean;
  takenBy: string | null;
  suggestedName: string | null;
}
