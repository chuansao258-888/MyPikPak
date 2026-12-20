import { useEffect } from "react";
import { zhCN } from "../../locales/zh-CN";

const MIME = "application/x-mypikpak-collection";
type DragPayload = { kind: "entries"; entryIds: string[] };

export function useCollectionSidebarDrop(onOpenPicker?: (entryIds: string[]) => void) {
  useEffect(() => {
    const target = document.querySelector<HTMLButtonElement>(`.mp-nav-item[aria-label="${zhCN.shell.navLibrary}"]`);
    if (!target || !onOpenPicker) return;
    const isCollectionDrag = (event: DragEvent) => event.dataTransfer?.types.includes(MIME) ?? false;
    const clearHighlight = () => { delete target.dataset.collectionsDrop; };
    const over = (event: DragEvent) => {
      if (!isCollectionDrag(event)) return;
      event.preventDefault(); target.dataset.collectionsDrop = "true";
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
    };
    const leave = (event: DragEvent) => {
      if (event.relatedTarget instanceof Node && target.contains(event.relatedTarget)) return;
      clearHighlight();
    };
    const drop = (event: DragEvent) => {
      if (!isCollectionDrag(event)) return;
      event.preventDefault(); clearHighlight();
      try {
        const payload = JSON.parse(event.dataTransfer!.getData(MIME)) as DragPayload;
        if (payload.kind === "entries" && payload.entryIds.length) onOpenPicker(payload.entryIds);
      } catch { /* Ignore malformed data from unrelated drag sources. */ }
    };
    target.addEventListener("dragover", over); target.addEventListener("dragleave", leave); target.addEventListener("drop", drop);
    return () => { target.removeEventListener("dragover", over); target.removeEventListener("dragleave", leave); target.removeEventListener("drop", drop); clearHighlight(); };
  }, [onOpenPicker]);
}
