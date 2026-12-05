import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

interface SearchScrollRestoreOptions {
  active: boolean;
  query: { keyword: string; filter: string | null; token: number };
  page: RefObject<HTMLDivElement | null>;
}

export function useSearchScrollRestore({ active, query, page }: SearchScrollRestoreOptions) {
  const activeRef = useRef(active);
  activeRef.current = active;
  const scrollMemory = useRef(new Map<string, number>());
  const scrollKey = JSON.stringify([query.keyword, query.filter]);
  const scrollKeyRef = useRef(scrollKey);
  scrollKeyRef.current = scrollKey;
  const queryTokenRef = useRef(query.token);
  if (active && queryTokenRef.current !== query.token) {
    scrollMemory.current.delete(scrollKey);
    queryTokenRef.current = query.token;
  }
  const targetScrollTop = scrollMemory.current.get(scrollKey) ?? 0;

  useEffect(() => {
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    const record = () => {
      if (activeRef.current) {
        const memory = scrollMemory.current;
        const key = scrollKeyRef.current;
        memory.delete(key);
        memory.set(key, Math.max(0, scroll.scrollTop));
        if (memory.size > 50) memory.delete(memory.keys().next().value!);
      }
    };
    scroll.addEventListener("scroll", record, { passive: true });
    return () => scroll.removeEventListener("scroll", record);
  }, []);

  useLayoutEffect(() => {
    if (!active) return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    if (scroll.scrollTop !== targetScrollTop) scroll.scrollTop = targetScrollTop;
  }, [active, query.token, scrollKey, targetScrollTop]);

  return targetScrollTop;
}
