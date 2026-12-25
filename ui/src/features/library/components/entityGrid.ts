import type { LibraryEntity } from "../../../domain/library";

/** CONS-R14/R17: single click selects, double-click/Enter opens. */
export interface EntityGridItemProps {
  onOpen: (entity: LibraryEntity) => void;
  selectedIds?: readonly string[];
  onSelect?: (entity: LibraryEntity, modifiers: { additive: boolean; range: boolean }) => void;
  onContext?: (entity: LibraryEntity, anchor: HTMLElement, x: number, y: number) => void;
  onClearSelection?: () => void;
}
