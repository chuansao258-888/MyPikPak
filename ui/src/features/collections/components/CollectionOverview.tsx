import type { CollectionNode } from "../../../domain/collections";
import type { CollectionEntry } from "../../../components/FileCard";
import { Icon } from "../../../components/Icon";
import { ActionButton } from "../../../components/ActionButton";
import { CoverImage } from "./works/CoverImage";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

export interface CinemaShelf { count: number; posters: CollectionEntry[] }

interface Props {
  hostedInLibrary?: boolean;
  roots: CollectionNode[];
  allNodes?: CollectionNode[];
  shelves?: ReadonlyMap<string, CinemaShelf>;
  thumbnails?: ReadonlyMap<string, string>;
  /** CONS-R14/LUB-CR-10: single click selects, double-click/Enter opens. */
  selectedIds?: readonly string[];
  onSelect?: (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onOpen: (id: string) => void;
  onContext?: (id: string, name: string, anchor: HTMLElement, x: number, y: number) => void;
  onClearSelection?: () => void;
}

function countLabel(t: ReturnType<typeof collectionsCopy>, childCount: number, workCount: number): string {
  const parts: string[] = [];
  if (childCount > 0) parts.push(t.childCount(childCount));
  if (workCount > 0) parts.push(t.workCount(workCount));
  return parts.join("，");
}

export function CollectionOverview({ hostedInLibrary = false, roots, allNodes, shelves, thumbnails, selectedIds = [], onSelect, onOpen, onContext, onClearSelection }: Props) {
  const t = collectionsCopy(hostedInLibrary);
  return <div className="mp-collection-overview" aria-label={t.overviewLabel}
    onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
    {roots.map((node) => {
      const shelf = shelves?.get(node.collectionId);
      const childCount = (allNodes ?? roots).filter((child) => child.parentId === node.collectionId).length;
      const posters = shelf?.posters.slice(0, 3) ?? [];
      const counts = countLabel(t, childCount, shelf?.count ?? 0);
      const selected = selectedIds.includes(node.collectionId);
      return <ActionButton intent="row" key={node.collectionId} className="mp-collection-overview-card mp-cinema-shelf" aria-label={t.overviewCardLabel(node.name, counts)}
        aria-selected={selected}
        onClick={(event) => onSelect?.(node.collectionId, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey })}
        onDoubleClick={() => onOpen(node.collectionId)}
        onKeyDown={(event) => {
          if (event.key === "Enter") { event.preventDefault(); onOpen(node.collectionId); }
          else if (event.key === " " || event.key === "Spacebar") { event.preventDefault(); onSelect?.(node.collectionId, { additive: true, range: false }); }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          onContext?.(node.collectionId, node.name, event.currentTarget, event.clientX, event.clientY);
        }}>
        <span className="mp-cinema-fan" aria-hidden="true">
          {[0, 1, 2].map((index) => {
            const poster = posters[index];
            const url = poster ? thumbnails?.get(poster.id) : undefined;
            return <span key={poster?.id ?? index} className={url ? "mp-cinema-fan-frame" : "mp-cinema-fan-placeholder"}>{url ? <CoverImage src={url} placeholder={<Icon name="video" size={16} />} /> : <Icon name="video" size={16} />}</span>;
          })}
        </span>
        <span className="mp-collection-card-copy">
          <span className="mp-collection-overview-name mp-text-truncate" title={node.name}>{node.name}</span>
          <span className="mp-collection-overview-count mp-text-truncate" title={counts}>{counts}</span>
        </span>
      </ActionButton>;
    })}
  </div>;
}
