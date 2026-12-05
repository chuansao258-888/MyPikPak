import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";
import type { DriveEntry } from "../../src/domain/drive";

export function createSyntheticCollections(accountFor: (session: string) => string, findEntry: (account: string, id: string) => DriveEntry | null) {
  const accounts = new Map<string, { nodes: CollectionNode[]; items: Map<string, Set<string>> }>();
  const state = (session: string) => {
    const account = accountFor(session);
    let data = accounts.get(account);
    if (!data) { data = { nodes: [], items: new Map() }; accounts.set(account, data); }
    return data;
  };
  let nextId = 0;
  const port: CollectionsPort = {
    async listTree(input) { const data = state(input.expectedSessionId); return [...data.nodes].sort((a, b) => a.createdAtMs - b.createdAtMs || (a.collectionId < b.collectionId ? -1 : a.collectionId > b.collectionId ? 1 : 0)).map((node) => ({ ...node, itemCount: data.items.get(node.collectionId)?.size ?? 0 })); },
    async create(input) { const data = state(input.expectedSessionId); const now = Date.now(); const node = { collectionId: `collection-${++nextId}`, parentId: input.parentId ?? null, name: input.name, itemCount: 0, createdAtMs: now, updatedAtMs: now }; data.nodes.push(node); data.items.set(node.collectionId, new Set()); return node; },
    async rename(input) { const node = state(input.expectedSessionId).nodes.find((item) => item.collectionId === input.collectionId); if (!node) throw new Error("missing collection"); node.name = input.name; return { ...node }; },
    async delete(input) { const data = state(input.expectedSessionId); const ids = new Set([input.collectionId]); let size = 0; while (size !== ids.size) { size = ids.size; for (const node of data.nodes) if (node.parentId && ids.has(node.parentId)) ids.add(node.collectionId); } const snapshot = { root: data.nodes.find((node) => node.collectionId === input.collectionId)!, descendants: data.nodes.filter((node) => ids.has(node.collectionId) && node.collectionId !== input.collectionId), items: [...ids].flatMap((id) => [...(data.items.get(id) ?? [])].map((entryId) => ({ collectionId: id, entryId, addedAt: 0 }))) }; const map = (node: CollectionNode) => ({ id: node.collectionId, parentId: node.parentId, name: node.name, createdAt: node.createdAtMs, updatedAt: node.updatedAtMs }); const result = { root: map(snapshot.root), descendants: snapshot.descendants.map(map), items: snapshot.items }; data.nodes = data.nodes.filter((node) => !ids.has(node.collectionId)); for (const id of ids) data.items.delete(id); return result; },
    async deletePreview(input) { const data = state(input.expectedSessionId); const ids = new Set([input.collectionId]); let size = 0; while (size !== ids.size) { size = ids.size; for (const node of data.nodes) if (node.parentId && ids.has(node.parentId)) ids.add(node.collectionId); } return { descendants: ids.size - 1, distinctItems: new Set([...ids].flatMap((id) => [...(data.items.get(id) ?? [])])).size }; },
    async restore(input) { const data = state(input.expectedSessionId); const nodes = [input.snapshot.root, ...input.snapshot.descendants]; if (nodes.some((node) => data.nodes.some((current) => current.collectionId === node.id)) || (input.snapshot.root.parentId && !data.nodes.some((node) => node.collectionId === input.snapshot.root.parentId))) throw { code: "invalid_input" }; data.nodes.push(...nodes.map((node) => ({ collectionId: node.id, parentId: node.parentId, name: node.name, itemCount: 0, createdAtMs: node.createdAt, updatedAtMs: node.updatedAt }))); for (const node of nodes) data.items.set(node.id, new Set()); for (const item of input.snapshot.items) data.items.get(item.collectionId)?.add(item.entryId); return null; },
    async listItems(input) { return [...(state(input.expectedSessionId).items.get(input.collectionId) ?? [])].map((entryId) => ({ entryId, addedAtMs: 0, entry: findEntry(accountFor(input.expectedSessionId), entryId) })); },
    async setMemberships(input) { const data = state(input.expectedSessionId); for (const id of input.addCollectionIds) for (const entry of input.entryIds) data.items.get(id)?.add(entry); for (const id of input.removeCollectionIds) for (const entry of input.entryIds) data.items.get(id)?.delete(entry); return null; },
    async removeItems(input) { const items = state(input.expectedSessionId).items.get(input.collectionId); for (const id of input.entryIds) items?.delete(id); return null; },
    async entryMemberships(input) { const data = state(input.expectedSessionId); return input.entryIds.map((entryId) => ({ entryId, collectionIds: [...data.items].filter(([, items]) => items.has(entryId)).map(([id]) => id) })); },
  };
  const purge = (session: string, ids: string[]) => { for (const items of state(session).items.values()) for (const id of ids) items.delete(id); };
  return { port, purge };
}
