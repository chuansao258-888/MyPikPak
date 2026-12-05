import { Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

export function CollectionOverview({ roots, onOpen }: { roots: CollectionNode[]; onOpen: (id: string) => void }) {
  return <div className="mp-collection-overview" aria-label="合集总览">
    {roots.map((node) => <button key={node.collectionId} type="button" className="mp-collection-overview-card" onClick={() => onOpen(node.collectionId)}>
      <Icon name="folder" size={20} /><span className="mp-collection-overview-name">{node.name}</span><span className="mp-collection-overview-count">{node.itemCount} 个项目</span>
    </button>)}
  </div>;
}
