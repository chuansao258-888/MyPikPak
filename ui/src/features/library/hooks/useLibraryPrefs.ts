import { useEffect, useState } from "react";
import type { LibrarySort } from "../../../domain/library";
import { PREFS_KEY_PREFIX } from "../domain/snapshot";

export const LIBRARY_SEGMENTS = ["works", "actors", "series", "studios", "tags", "collections"] as const;
export type LibrarySegment = (typeof LIBRARY_SEGMENTS)[number];

function storedSegment(value: string | null): LibrarySegment {
  return LIBRARY_SEGMENTS.includes(value as LibrarySegment) ? (value as LibrarySegment) : "works";
}

function storedSort(value: string | null): LibrarySort {
  return value && ["added", "releaseDate", "code", "title"].includes(value) ? value as LibrarySort : "added";
}

/** LIB-B04: the chosen segment persists per account. */
export function useLibraryPrefs(accountKey: string) {
  const key = `${PREFS_KEY_PREFIX}${accountKey}`;
  const [segment, setSegment] = useState<LibrarySegment>(() => {
    try {
      return storedSegment(localStorage.getItem(key));
    } catch {
      return "works";
    }
  });
  const [sort, setSort] = useState<LibrarySort>(() => { try { return storedSort(localStorage.getItem(`${key}:sort`)); } catch { return "added"; } });
  /** SCRX R13: default checked; remembered per account via localStorage. */
  const [scrapeSubtitles, setScrapeSubtitles] = useState<boolean>(() => {
    try { return localStorage.getItem(`${key}:scrape-subtitles`) !== "0"; } catch { return true; }
  });
  useEffect(() => {
    try {
      localStorage.setItem(key, segment);
    } catch {
      /* storage may be unavailable */
    }
  }, [key, segment]);
  useEffect(() => {
    try { localStorage.setItem(`${key}:sort`, sort); } catch { /* storage may be unavailable */ }
  }, [key, sort]);
  useEffect(() => {
    try { localStorage.setItem(`${key}:scrape-subtitles`, scrapeSubtitles ? "1" : "0"); } catch { /* storage may be unavailable */ }
  }, [key, scrapeSubtitles]);
  return { segment, setSegment, sort, setSort, scrapeSubtitles, setScrapeSubtitles };
}
