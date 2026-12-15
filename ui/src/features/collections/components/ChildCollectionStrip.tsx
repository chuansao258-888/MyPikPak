import { Button, Icon } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

interface Props {
  children: CollectionNode[];
  allNodes?: CollectionNode[];
  previews?: ReadonlyMap<string, readonly string[]>;
  onOpen: (id: string) => void;
  /** CONS-R14/LUB-CR-10: single click selects, double-click/Enter opens. */
  selectedIds?: readonly string[];
  onSelect?: (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onContext?: (id: string, name: string, anchor: HTMLElement, x: number, y: number) => void;
  onClearSelection?: () => void;
}

export function ChildCollectionStrip({ children, allNodes = children, previews, onOpen, selectedIds = [], onSelect, onContext, onClearSelection }: Props) {
  if (!children.length) return null;
  return <section className="mp-child-collection-strip" aria-label="子合集">
    <h2>子合集</h2>
    <div onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
      {children.map((node) => <Button key={node.collectionId} variant="secondary" className="mp-child-collection-card"
        aria-selected={selectedIds.includes(node.collectionId)}
        onClick={(event) => onSelect?.(node.collectionId, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey })}
        onDoubleClick={() => onOpen(node.collectionId)}
        onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); onOpen(node.collectionId); } }}
        onContextMenu={(event) => { event.preventDefault(); onContext?.(node.collectionId, node.name, event.currentTarget, event.clientX, event.clientY); }}>
        <Icon name="collection" size={16} /><span className="mp-collection-card-copy"><span className="mp-collection-card-name" title={node.name}>{node.name}</span><span className="mp-child-collection-summary" title={`${node.directItemCount} 个直接项目`}>{allNodes.filter((item) => item.parentId === node.collectionId).length} 个子合集 · {node.itemCount} 个项目</span></span>
        <span className="mp-collection-card-mosaic" aria-hidden="true">{(previews?.get(node.collectionId) ?? []).slice(0, 3).map((url) => <img key={url} src={url} alt="" />)}</span>
      </Button>)}
    </div>
  </section>;
}
