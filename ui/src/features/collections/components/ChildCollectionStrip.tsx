import { Button, Icon } from "../../../components";
import { Thumb } from "../../../components/Thumb";
import type { CollectionNode } from "../../../domain/collections";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

interface Props {
  hostedInLibrary?: boolean;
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

export function ChildCollectionStrip({ hostedInLibrary = false, children, allNodes = children, previews, onOpen, selectedIds = [], onSelect, onContext, onClearSelection }: Props) {
  const t = collectionsCopy(hostedInLibrary);
  if (!children.length) return null;
  return <section className="mp-child-collection-strip" aria-label={t.childCollections}>
    <h2>{t.childCollections}</h2>
    <div onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
      {children.map((node) => <Button key={node.collectionId} variant="secondary" className="mp-child-collection-card"
        aria-selected={selectedIds.includes(node.collectionId)}
        onClick={(event) => onSelect?.(node.collectionId, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey })}
        onDoubleClick={() => onOpen(node.collectionId)}
        onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); onOpen(node.collectionId); } }}
        onContextMenu={(event) => { event.preventDefault(); onContext?.(node.collectionId, node.name, event.currentTarget, event.clientX, event.clientY); }}>
        <Icon name="collection" size={16} /><span className="mp-collection-card-copy"><span className="mp-collection-card-name mp-text-truncate" title={node.name}>{node.name}</span><span className="mp-child-collection-summary mp-text-truncate" title={t.directItems(node.directItemCount)}>{t.childSummary(allNodes.filter((item) => item.parentId === node.collectionId).length, node.itemCount)}</span></span>
        <span className="mp-collection-card-mosaic" aria-hidden="true">{(previews?.get(node.collectionId) ?? []).slice(0, 3).map((url) => <Thumb key={url} src={url} />)}</span>
      </Button>)}
    </div>
  </section>;
}
