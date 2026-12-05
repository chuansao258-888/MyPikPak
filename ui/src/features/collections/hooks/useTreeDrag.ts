import { useState } from "react";

const MIME = "application/x-mypikpak-collection";
export type CollectionDrag = { kind: "node"; collectionId: string } | { kind: "entries"; entryIds: string[] };
export type DropMode = "before" | "child" | "after";

export function useTreeDrag() {
  const [target, setTarget] = useState<{ id: string; mode: DropMode } | null>(null);
  const start = (event: React.DragEvent, value: CollectionDrag) => {
    event.dataTransfer.setData(MIME, JSON.stringify(value));
    event.dataTransfer.effectAllowed = value.kind === "node" ? "move" : "copyMove";
  };
  const over = (event: React.DragEvent<HTMLElement>, id: string) => {
    if (!event.dataTransfer.types.includes(MIME)) return;
    event.preventDefault();
    const rect = event.currentTarget.getBoundingClientRect();
    const ratio = (event.clientY - rect.top) / rect.height;
    const mode: DropMode = ratio < 0.25 ? "before" : ratio > 0.75 ? "after" : "child";
    setTarget({ id, mode });
  };
  const drop = (event: React.DragEvent<HTMLElement>) => {
    event.preventDefault();
    setTarget(null);
    try { return { payload: JSON.parse(event.dataTransfer.getData(MIME)) as CollectionDrag, shift: Boolean(event.shiftKey) }; }
    catch { return null; }
  };
  const clear = () => setTarget(null);
  return { target, start, over, drop, clear };
}
