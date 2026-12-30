import { useRef, useState } from "react";
import { ActionButton } from "../../../components/ActionButton";
import type { LibraryEntity } from "../../../domain/library";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { useRowPitch } from "../../../components/useRowPitch";
import { Thumb } from "../../../components/Thumb";
import { zhCN } from "../../../locales/zh-CN";
import { gridColumns, moveGridFocus } from "../../../components/gridNavigation";
import type { EntityGridItemProps } from "./entityGrid";

const ENTITY_CARD_ROW_HEIGHT = 250;

interface Props extends EntityGridItemProps {
  items: LibraryEntity[];
  coverFor: (folderId: string) => string | undefined;
}

/** LIB-B06: series/studio cards fan the three most recently added works.
 *  H0-L30: virtualised like the actor grid. */
export function EntityCardGrid({ items, coverFor, onOpen, selectedIds = [], onSelect, onContext, onClearSelection }: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const rowHeight = useRowPitch({ listRef, cardSelector: ".mp-lib-entity-card", initial: ENTITY_CARD_ROW_HEIGHT });
  const { startIndex, endIndex, spacerStyle } = useVirtualRows({
    itemCount: items.length,
    viewMode: "grid",
    containerRef,
    listBodyRef: listRef,
    rowHeight,
    scrollSelector: ".mp-library-panel",
    overscanViewport: true,
  });
  const rendered = items.slice(startIndex, endIndex + 1);
  const ids = rendered.map((entity) => String(entity.entityId));
  const activeId = focusId && ids.includes(focusId) ? focusId : ids[0] ?? null;
  return <div className="mp-lib-entity-scroll" ref={containerRef} onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
    <div className="mp-lib-entity-grid" role="listbox" aria-label={zhCN.library.entities.entityGrid} ref={listRef} style={spacerStyle}
      onClick={(event) => { if (event.target === event.currentTarget) onClearSelection?.(); }}>
      {rendered.map((entity) => {
        const id = String(entity.entityId);
        const covers = entity.recentFolderIds
          .map((folder) => coverFor(folder))
          .filter((url): url is string => Boolean(url))
          .slice(0, 3);
        return <ActionButton intent="row" key={entity.entityId} role="option" className="mp-lib-entity-card"
          data-entity-id={entity.entityId} aria-selected={selectedIds.includes(id)} tabIndex={activeId === id ? 0 : -1}
          onClick={(event) => onSelect?.(entity, { additive: event.ctrlKey || event.metaKey, range: event.shiftKey })}
          onDoubleClick={() => onOpen(entity)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              onOpen(entity);
              return;
            }
            if (!/^Arrow(Left|Right|Up|Down)$/.test(event.key)) return;
            event.preventDefault();
            const next = moveGridFocus(ids, id, event.key, gridColumns(listRef.current));
            if (next !== null) {
              setFocusId(next);
              listRef.current?.querySelector<HTMLElement>(`[data-entity-id="${next}"]`)?.focus();
            }
          }}
          onContextMenu={(event) => {
            event.preventDefault();
            onContext?.(entity, event.currentTarget, event.clientX, event.clientY);
          }}>
          <span className="mp-lib-fan" data-sheets={covers.length} aria-hidden="true">
            {covers.length === 0
              ? <span className="mp-lib-fan-slot mp-lib-fan-slot--single">
                  <Thumb src={undefined} kind="cover" fallback={<span className="mp-lib-fan-fallback">{entity.name.charAt(0)}</span>} />
                </span>
              : covers.map((url, index) => (
                  <span key={index} className={`mp-lib-fan-slot mp-lib-fan-slot--${index}`}>
                    <Thumb src={url} kind="cover" fallback={<span className="mp-lib-fan-fallback">{entity.name.charAt(0)}</span>} />
                  </span>
                ))}
          </span>
          <span className="mp-lib-entity-card-name mp-text-truncate" title={entity.name}>{entity.name}</span>
          <span className="mp-lib-entity-count">{zhCN.library.entities.works(entity.count)}</span>
        </ActionButton>;
      })}
    </div>
  </div>;
}
