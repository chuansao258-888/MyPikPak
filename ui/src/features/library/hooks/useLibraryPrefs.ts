import { useEffect, useState } from "react";
import type { LibrarySort } from "../../../domain/library";
export type LibrarySegment = "works" | "collections";
export function useLibraryPrefs(accountKey: string) {
  const key = `mypikpak:library:prefs:${accountKey}`;
  const [segment, setSegment] = useState<LibrarySegment>(() => { try { return localStorage.getItem(key) === "collections" ? "collections" : "works"; } catch { return "works"; } });
  const [sort, setSort] = useState<LibrarySort>("added");
  useEffect(() => { try { localStorage.setItem(key, segment); } catch { /* storage may be unavailable */ } }, [key, segment]);
  return { segment, setSegment, sort, setSort };
}
