import { Button, Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

export function ChildCollectionStrip({ children, allNodes = children, previews, onOpen }: { children: CollectionNode[]; allNodes?: CollectionNode[]; previews?: ReadonlyMap<string, readonly string[]>; onOpen: (id: string) => void }) {
  if (!children.length) return null;
  return <section className="mp-child-collection-strip" aria-label="子合集">
    <h2>子合集</h2>
    <div>{children.map((node) => <Button key={node.collectionId} variant="secondary" className="mp-child-collection-card" onDoubleClick={() => onOpen(node.collectionId)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); onOpen(node.collectionId); } }}>
      <Icon name="collection" size={16} /><span className="mp-collection-card-copy"><span className="mp-collection-card-name" title={node.name}>{node.name}</span><span className="mp-child-collection-summary" title={`${node.directItemCount} 个直接项目`}>{allNodes.filter((item) => item.parentId === node.collectionId).length} 个子合集 · {node.itemCount} 个项目</span></span>
      <span className="mp-collection-card-mosaic" aria-hidden="true">{(previews?.get(node.collectionId) ?? []).slice(0, 3).map((url) => <img key={url} src={url} alt="" />)}</span>
    </Button>)}</div>
  </section>;
}
