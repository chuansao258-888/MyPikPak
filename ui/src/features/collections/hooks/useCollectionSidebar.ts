import { useCallback, useEffect, useLayoutEffect, useState } from "react";

interface SidebarState { width: number; collapsed: boolean }
const DEFAULT_WIDTH = 256;
const MIN_WIDTH = 200;
const MAX_WIDTH = 400;

function readState(key: string): SidebarState {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null") as Partial<SidebarState> | null;
    return { width: Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, Number(value?.width) || DEFAULT_WIDTH)), collapsed: Boolean(value?.collapsed) };
  } catch { return { width: DEFAULT_WIDTH, collapsed: false }; }
}

export function useCollectionSidebar(accountKey: string) {
  const key = `mypikpak.collections.sidebar:${encodeURIComponent(accountKey)}`;
  const [stored, setStored] = useState(() => ({ key, value: readState(key) }));
  const value = stored.key === key ? stored.value : readState(key);
  const [isNarrow, setIsNarrow] = useState(() => typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(max-width: 1024px)").matches);
  const [drawerOpen, setDrawerOpen] = useState(false);

  useEffect(() => {
    try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* Keep the preference for this session. */ }
  }, [key, value]);
  useEffect(() => {
    if (typeof window.matchMedia !== "function") {
      const update = () => setIsNarrow(false);
      window.addEventListener("resize", update); update();
      return () => window.removeEventListener("resize", update);
    }
    const query = window.matchMedia("(max-width: 1024px)");
    const update = () => setIsNarrow(query.matches);
    const onChange = () => { update(); setDrawerOpen(false); };
    update(); query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, []);

  const update = useCallback((next: Partial<SidebarState>) => setStored((old) => {
    const current = old.key === key ? old.value : readState(key);
    const merged = { ...current, ...next };
    return { key, value: merged };
  }), [key]);
  const collapsed = isNarrow ? !drawerOpen : value.collapsed;
  useLayoutEffect(() => {
    if (isNarrow && drawerOpen) document.querySelector<HTMLElement>(".mp-collection-collapse-button, .mp-collection-tree-item")?.focus();
  }, [drawerOpen, isNarrow]);
  const open = () => {
    if (isNarrow) { setDrawerOpen(true); return; }
    update({ collapsed: false });
    requestAnimationFrame(() => document.querySelector<HTMLElement>(".mp-collection-collapse-button, .mp-collection-tree-item")?.focus());
  };
  const close = useCallback((restoreFocus = false) => {
    setDrawerOpen(false);
    if (restoreFocus) requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(".mp-collection-show-tree")?.focus());
  }, []);
  const toggle = () => {
    if (isNarrow) { if (drawerOpen) close(true); else setDrawerOpen(true); }
    else update({ collapsed: !value.collapsed });
  };
  const resize = (delta: number) => {
    const next = value.width + delta;
    if (next < 160) update({ collapsed: true });
    else update({ width: Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, next)), collapsed: false });
  };
  const resetWidth = () => update({ width: DEFAULT_WIDTH, collapsed: false });
  return { width: value.width, collapsed, isNarrow, drawerOpen, open, close, toggle, resize, resetWidth };
}
