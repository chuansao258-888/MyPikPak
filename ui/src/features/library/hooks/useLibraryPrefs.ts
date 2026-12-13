import { useEffect, useState } from "react";
import type { LibrarySort } from "../../../domain/library";
import { PREFS_KEY_PREFIX } from "../domain/snapshot";

export type LibrarySegment = "works" | "collections";

/** LIB-B04: the chosen segment persists per account. */
export function useLibraryPrefs(accountKey: string) {
  const key = `${PREFS_KEY_PREFIX}${accountKey}`;
  const [segment, setSegment] = useState<LibrarySegment>(() => {
    try {
      return localStorage.getItem(key) === "collections" ? "collections" : "works";
    } catch {
      return "works";
    }
  });
  const [sort, setSort] = useState<LibrarySort>("added");
  useEffect(() => {
    try {
      localStorage.setItem(key, segment);
    } catch {
      /* storage may be unavailable */
    }
  }, [key, segment]);
  return { segment, setSegment, sort, setSort };
}
