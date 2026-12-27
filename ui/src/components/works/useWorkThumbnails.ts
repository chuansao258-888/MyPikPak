import { useEffect, useRef, type RefObject } from "react";
import type { DriveEntry, WorkDetail } from "./types";
import { resolveCoverEntry } from "./coverEntry";

export function useWorkThumbnails(ref: RefObject<HTMLElement | null>, detail: WorkDetail | null, publish?: (entries: DriveEntry[]) => void) {
  // The work page passes an inline handler; re-observing the page on every
  // parent render created a publish → thumbnail → publish feedback loop.
  const publishRef = useRef(publish);
  publishRef.current = publish;
  useEffect(() => {
    const page = ref.current;
    if (!page || !detail || !publishRef.current) return;
    const entries = new Map([...detail.videos.map((video) => video.entry), ...detail.stills].map((entry) => [entry.id, entry]));
    const cover = resolveCoverEntry(detail);
    if (cover && !entries.has(cover.id)) {
      entries.set(cover.id, cover);
    }
    const elements = [...page.querySelectorAll<HTMLElement>("[data-work-thumbnail]")];
    if (typeof IntersectionObserver === "undefined") return;
    const visible = new Set<HTMLElement>();
    const observer = new IntersectionObserver((changes) => {
      for (const change of changes) {
        const node = change.target as HTMLElement;
        if (change.isIntersecting) visible.add(node);
        else visible.delete(node);
      }
      const ids = new Set([...visible].map((node) => node.dataset.workThumbnail ?? ""));
      publishRef.current?.([...ids].flatMap((id) => { const entry = entries.get(id); return entry ? [entry] : []; }));
    }, { root: page.closest(".mp-collections-scroll") });
    for (const element of elements) observer.observe(element);
    return () => observer.disconnect();
  }, [ref, detail]);
}
