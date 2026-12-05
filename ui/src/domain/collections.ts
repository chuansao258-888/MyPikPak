import type { DriveEntry } from "./drive";

export interface CollectionNode {
  collectionId: string;
  parentId: string | null;
  name: string;
  itemCount: number;
  directItemCount: number;
  createdAtMs: number;
  updatedAtMs: number;
}
export interface CollectionItem { entryId: string; addedAtMs: number; entry: DriveEntry | null }
export interface DeletedCollectionNode { id: string; parentId: string | null; name: string; createdAt: number; updatedAt: number; sortKey: number }
export interface DeletedCollectionItem { collectionId: string; entryId: string; addedAt: number }
export interface DeletedCollectionSnapshot { root: DeletedCollectionNode; descendants: DeletedCollectionNode[]; items: DeletedCollectionItem[] }
export interface CollectionDeletePreview { descendants: number; distinctItems: number }
type Session = { expectedSessionId: string };
type CollectionId = Session & { collectionId: string };
type Entries = Session & { entryIds: string[] };
export interface CollectionsPort {
  listTree(input: Session): Promise<CollectionNode[]>;
  create(input: Session & { parentId?: string | null; name: string }): Promise<CollectionNode>;
  rename(input: CollectionId & { name: string }): Promise<CollectionNode>;
  move(input: Session & { collectionId: string; newParentId: string | null; beforeId: string | null }): Promise<null>;
  delete(input: CollectionId): Promise<DeletedCollectionSnapshot>;
  restore(input: Session & { snapshot: DeletedCollectionSnapshot }): Promise<null>;
  deletePreview(input: CollectionId): Promise<CollectionDeletePreview>;
  listItems(input: CollectionId & { includeDescendants: boolean }): Promise<CollectionItem[]>;
  setMemberships(input: Entries & { addCollectionIds: string[]; removeCollectionIds: string[] }): Promise<null>;
  removeItems(input: CollectionId & { entryIds: string[] }): Promise<null>;
  entryMemberships(input: Entries): Promise<{ entryId: string; collectionIds: string[] }[]>;
}
