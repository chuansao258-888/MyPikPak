import { useRef } from "react";
import type { TransferTask } from "../state/types";

export function useTaskListNavigation(visible: TransferTask[], scrollToIndex: (index: number) => void) {
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());

  const handleArrowNav = (currentId: string, direction: "next" | "prev") => {
    const index = visible.findIndex((task) => task.transferId === currentId);
    if (index === -1) return;
    const target = visible[direction === "next" ? Math.min(visible.length - 1, index + 1) : Math.max(0, index - 1)];
    if (target) {
      const element = itemRefs.current.get(target.transferId);
      if (element) element.focus();
      else {
        scrollToIndex(visible.indexOf(target));
        requestAnimationFrame(() => itemRefs.current.get(target.transferId)?.focus());
      }
    }
  };

  const registerRef = (id: string) => (el: HTMLElement | null) => {
    if (el) itemRefs.current.set(id, el);
    else itemRefs.current.delete(id);
  };

  return { itemRefs, handleArrowNav, registerRef };
}
