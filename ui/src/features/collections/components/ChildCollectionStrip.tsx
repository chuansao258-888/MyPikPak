import { Button, Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

export function ChildCollectionStrip({ children, onOpen }: { children: CollectionNode[]; onOpen: (id: string) => void }) {
  if (!children.length) return null;
  return <section className="mp-child-collection-strip" aria-label="子合集">
    <h2>子合集</h2>
    <div>{children.map((node) => <Button key={node.collectionId} variant="secondary" onClick={() => onOpen(node.collectionId)}>
      <Icon name="folder" size={16} /><span>{node.name}</span><span title={`${node.directItemCount} 个直接项目`}>{node.itemCount}</span>
    </Button>)}</div>
  </section>;
}
