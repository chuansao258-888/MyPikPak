import { Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

export function CollectionOverview({ roots, allNodes, previews, onOpen }: { roots: CollectionNode[]; allNodes?: CollectionNode[]; previews?: ReadonlyMap<string, readonly string[]>; onOpen: (id: string) => void }) {
  return <div className="mp-collection-overview" aria-label="合集总览">
    {roots.map((node) => <button key={node.collectionId} type="button" className="mp-collection-overview-card" onClick={() => onOpen(node.collectionId)}>
      <Icon name="collection" size={20} /><span className="mp-collection-card-copy"><span className="mp-collection-overview-name">{node.name}</span><span className="mp-collection-overview-count">{allNodes?.some((child) => child.parentId === node.collectionId) ? `${allNodes.filter((child) => child.parentId === node.collectionId).length} 个子合集 · ` : ""}{node.itemCount} 个项目</span></span>
      <span className="mp-collection-card-mosaic" aria-hidden="true">{(previews?.get(node.collectionId) ?? []).slice(0, 3).map((url) => <img key={url} src={url} alt="" />)}</span>
    </button>)}
  </div>;
}
