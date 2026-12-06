import type { CollectionNode } from "../../domain/collections";

export function collectionPath(tree: CollectionNode[], id: string | null) {
  const nodes = new Map(tree.map((node) => [node.collectionId, node]));
  const path: CollectionNode[] = [];
  const seen = new Set<string>();
  while (id && !seen.has(id)) {
    const node = nodes.get(id);
    if (!node) break;
    seen.add(id);
    path.unshift(node);
    id = node.parentId;
  }
  return path;
}
