import type { CollectionNode } from "../../../domain/collections";
import type { CollectionEntry } from "../../../components/FileCard";
import { Icon } from "../../../components/Icon";
import { CoverImage } from "./works/CoverImage";

export interface CinemaShelf { count: number; posters: CollectionEntry[] }

function countLabel(childCount: number, workCount: number): string {
  const parts: string[] = [];
  if (childCount > 0) parts.push(`${childCount} 个子合集`);
  if (workCount > 0) parts.push(`${workCount} 部作品`);
  return parts.join("，");
}

export function CollectionOverview({ roots, allNodes, shelves, thumbnails, onOpen }: {
  roots: CollectionNode[];
  allNodes?: CollectionNode[];
  shelves?: ReadonlyMap<string, CinemaShelf>;
  thumbnails?: ReadonlyMap<string, string>;
  onOpen: (id: string) => void;
}) {
  return <div className="mp-collection-overview" aria-label="合集总览">
    {roots.map((node) => {
      const shelf = shelves?.get(node.collectionId);
      const childCount = (allNodes ?? roots).filter((child) => child.parentId === node.collectionId).length;
      const posters = shelf?.posters.slice(0, 3) ?? [];
      const counts = countLabel(childCount, shelf?.count ?? 0);
      return <button key={node.collectionId} type="button" className="mp-collection-overview-card mp-cinema-shelf" aria-label={`${node.name} 合集${counts ? ` ${counts}` : ""}`} onDoubleClick={() => onOpen(node.collectionId)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); onOpen(node.collectionId); } }}>
        <span className="mp-cinema-fan" aria-hidden="true">
          {[0, 1, 2].map((index) => {
            const poster = posters[index];
            const url = poster ? thumbnails?.get(poster.id) : undefined;
            return <span key={poster?.id ?? index} className={url ? "mp-cinema-fan-frame" : "mp-cinema-fan-placeholder"}>{url ? <CoverImage src={url} placeholder={<Icon name="video" size={16} />} /> : <Icon name="video" size={16} />}</span>;
          })}
        </span>
        <span className="mp-collection-card-copy">
          <span className="mp-collection-overview-name" title={node.name}>{node.name}</span>
          <span className="mp-collection-overview-count">{countLabel(childCount, shelf?.count ?? 0)}</span>
        </span>
      </button>;
    })}
  </div>;
}
