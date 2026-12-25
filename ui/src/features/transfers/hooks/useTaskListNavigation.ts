import { useRef } from "react";

export function useTaskListNavigation(visibleIds: readonly string[], scrollToIndex: (index: number) => void) {
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());

  const handleArrowNav = (currentId: string, direction: "next" | "prev") => {
    const index = visibleIds.indexOf(currentId);
    if (index === -1) return;
    const targetIndex = direction === "next"
      ? Math.min(visibleIds.length - 1, index + 1)
      : Math.max(0, index - 1);
    const targetId = visibleIds[targetIndex];
    if (!targetId) return;
    const element = itemRefs.current.get(targetId);
    if (element) {
      element.focus();
    } else {
      scrollToIndex(targetIndex);
      requestAnimationFrame(() => itemRefs.current.get(targetId)?.focus());
    }
  };

  const registerRef = (id: string) => (el: HTMLElement | null) => {
    if (el) itemRefs.current.set(id, el);
    else itemRefs.current.delete(id);
  };

  return { itemRefs, handleArrowNav, registerRef };
}
