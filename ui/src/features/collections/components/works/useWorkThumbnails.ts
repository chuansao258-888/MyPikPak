import { useEffect, type RefObject } from "react";
import type { WorkDetail } from "../../../../domain/collectionWorks";
import { toCollectionEntry } from "../../collectionItems";

export function useWorkThumbnails(ref: RefObject<HTMLElement | null>, detail: WorkDetail | null, publish?: (entries: ReturnType<typeof toCollectionEntry>[]) => void) {
  useEffect(() => {
    const page = ref.current;
    if (!page || !detail || !publish) return;
    const entries = new Map([...detail.videos.map((video) => video.entry), ...detail.stills].map((entry) => [entry.id, toCollectionEntry(entry)]));
    if (detail.cover && !entries.has(detail.cover.entryId)) {
      const { entryId, modifiedAt, source } = detail.cover;
      entries.set(entryId, toCollectionEntry({ id: entryId, name: "", kind: "file", category: source === "videoFrame" ? "video" : "image", modifiedAt, sizeBytes: null, starred: false }));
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
      publish([...ids].flatMap((id) => { const entry = entries.get(id); return entry ? [entry] : []; }));
    }, { root: page.closest(".mp-cinema-stage") });
    for (const element of elements) observer.observe(element);
    return () => observer.disconnect();
  }, [ref, detail, publish]);
}
