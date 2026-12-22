import { useCallback, useMemo, useState, type RefObject } from "react";
import { useBlankContextMenu } from "../../../components/useBlankClickClear";
import type { CollectionContextMenu } from "../components/CollectionEntryMenu";

export interface CollectionCardContext {
  id: string;
  name: string;
  anchor: HTMLElement;
  x: number;
  y: number;
}

export interface CollectionBlankContext {
  anchor: HTMLElement;
  x: number;
  y: number;
}

interface Options {
  contentRef: RefObject<HTMLElement | null>;
  blankMenuEnabled: boolean;
  setActiveId: (id: string | null) => void;
}

// reuse-ignore: moved page state and menus; it has no range rule of its own
export function useCollectionSelection({ contentRef, blankMenuEnabled, setActiveId }: Options) {
  const [selected, setSelected] = useState<string[]>([]);
  const [selectionAnchorId, setSelectionAnchorId] = useState<string | null>(null);
  // CONS-R14/LUB-CR-10: 合集总览 and 子合集 cards share one select-then-open model.
  const [selectedCollections, setSelectedCollections] = useState<string[]>([]);
  const [collectionContext, setCollectionContext] = useState<CollectionCardContext | null>(null);
  const [context, setContext] = useState<CollectionContextMenu | null>(null);
  const [blankContext, setBlankContext] = useState<CollectionBlankContext | null>(null);
  useBlankContextMenu(contentRef, blankMenuEnabled, (anchor, x, y) => {
    setContext(null);
    setBlankContext({ anchor, x, y });
  });
  const selectedSet = useMemo(() => new Set(selected), [selected]);
  const clearCollectionSelection = useCallback(() => {
    setSelectedCollections([]);
    setCollectionContext(null);
  }, []);
  const openCollectionCard = useCallback((id: string) => {
    setSelectedCollections([]);
    setCollectionContext(null);
    setSelected([]);
    setActiveId(id);
  }, [setActiveId]);
  const selectCollectionCard = (id: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelectedCollections((old) => modifiers.additive
      ? (old.includes(id) ? old.filter((value) => value !== id) : [...old, id])
      : [id]);
  };
  const openCollectionContext = (id: string, name: string, anchor: HTMLElement, x: number, y: number) => {
    setSelectedCollections((old) => old.includes(id) ? old : [id]);
    setCollectionContext({ id, name, anchor, x, y });
  };
  return {
    selected,
    setSelected,
    selectionAnchorId,
    setSelectionAnchorId,
    selectedCollections,
    setSelectedCollections,
    collectionContext,
    setCollectionContext,
    context,
    setContext,
    blankContext,
    setBlankContext,
    selectedSet,
    clearCollectionSelection,
    openCollectionCard,
    selectCollectionCard,
    openCollectionContext,
  };
}
