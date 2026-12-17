import { Button, Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";
import { zhCN } from "../../../locales/zh-CN";

export function CollectionBreadcrumb({ tree, activeId, onSelect }: { tree: CollectionNode[]; activeId: string; onSelect: (id: string) => void }) {
  const byId = new Map(tree.map((node) => [node.collectionId, node]));
  const path: CollectionNode[] = [];
  let node = byId.get(activeId);
  while (node) { path.unshift(node); node = node.parentId ? byId.get(node.parentId) : undefined; }
  return <nav className="mp-collection-breadcrumb" aria-label={zhCN.common.collectionsHeader.breadcrumb}>
    {path.map((part, index) => <span key={part.collectionId}>
      {index > 0 ? <span aria-hidden="true"> › </span> : null}
      {index === path.length - 1 ? <span aria-current="page" className="mp-text-truncate" title={part.name}><Icon name="collection" size={15} />{part.name}</span> : <Button variant="ghost" size="sm" onClick={() => onSelect(part.collectionId)}><Icon name="collection" size={15} />{part.name}</Button>}
    </span>)}
  </nav>;
}
