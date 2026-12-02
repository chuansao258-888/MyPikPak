import type { DriveEntry } from "./drive";

export interface CollectionNode {
  collectionId: string;
  parentId: string | null;
  name: string;
  itemCount: number;
  createdAtMs: number;
  updatedAtMs: number;
}
export interface CollectionItem { entryId: string; addedAtMs: number; entry: DriveEntry | null }
type Session = { expectedSessionId: string };
type CollectionId = Session & { collectionId: string };
type Entries = Session & { entryIds: string[] };
export interface CollectionsPort {
  listTree(input: Session): Promise<CollectionNode[]>;
  create(input: Session & { parentId?: string | null; name: string }): Promise<CollectionNode>;
  rename(input: CollectionId & { name: string }): Promise<CollectionNode>;
  delete(input: CollectionId): Promise<null>;
  listItems(input: CollectionId): Promise<CollectionItem[]>;
  setMemberships(input: Entries & { addCollectionIds: string[]; removeCollectionIds: string[] }): Promise<null>;
  removeItems(input: CollectionId & { entryIds: string[] }): Promise<null>;
  entryMemberships(input: Entries): Promise<{ entryId: string; collectionIds: string[] }[]>;
}
