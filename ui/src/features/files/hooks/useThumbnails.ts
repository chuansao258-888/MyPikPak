import { useCallback, useEffect, useRef, useState } from "react";
import type { CollectionEntry } from "../../../components";
import type { DrivePort, DrivePreviewChild } from "../state/types";

const THUMBNAIL_SCROLL_DEBOUNCE_MS = 80;
interface UseThumbnailsOptions { sessionId: string; drivePort: DrivePort; scope?: number }

export function useThumbnails({ sessionId, drivePort, scope = 0 }: UseThumbnailsOptions) {
  const [thumbnailUrls, setThumbnailUrls] = useState<Map<string, string>>(() => new Map());
  const [folderPreviews, setFolderPreviews] = useState<Map<string, DrivePreviewChild[]>>(() => new Map());
  const state = useRef({ key: "", session: "", generation: 0, resolved: new Map<string, string>(), pending: new Map<string, number>(), targets: new Map<string, string | null | undefined>(), queried: new Set<string>(), previews: new Map<string, DrivePreviewChild[]>(), visible: [] as readonly CollectionEntry[], timer: undefined as ReturnType<typeof setTimeout> | undefined, sent: false, request: 0 });
  const portRef = useRef(drivePort);
  portRef.current = drivePort;
  const key = `${sessionId}:${scope}`;
  const onVisibleEntriesChange = useCallback((visibleItems: readonly CollectionEntry[]) => {
    const s = state.current;
    if (s.key !== key) {
      if (s.timer) clearTimeout(s.timer);
      if (s.session && s.pending.size) void portRef.current.cancelThumbnails?.({ expectedSessionId: s.session, entryIds: [...s.pending.keys()] }).catch(() => {});
      s.key = key; s.session = sessionId; s.generation++; s.resolved.clear(); s.pending.clear(); s.targets.clear(); s.queried.clear(); s.previews.clear(); s.sent = false;
      setThumbnailUrls(new Map()); setFolderPreviews(new Map());
    }
    s.visible = visibleItems;
    const port = portRef.current;
    if (!sessionId) return;
    const missing = visibleItems.filter(item => item.kind === "folder" && !item.previewChildren && !s.queried.has(item.id)).map(item => item.id);
    if (port.folderPreviews && missing.length) {
      const generation = s.generation;
      for (const id of missing) s.queried.add(id);
      for (let i = 0; i < missing.length; i += 100) {
        const ids = missing.slice(i, i + 100);
        void port.folderPreviews({ expectedSessionId: sessionId, folderIds: ids }).then(result => {
          if (s.generation !== generation) return;
          for (const id of ids) s.previews.set(id, result[id] ?? []);
          setFolderPreviews(new Map(s.previews));
          onVisibleEntriesChange(s.visible);
        }).catch(() => {});
      }
    }
    const targets = new Map<string, string | null | undefined>();
    for (const item of visibleItems) {
      if (item.kind === "file" && (item.category === "image" || item.category === "video")) targets.set(item.id, item.modifiedAt);
      if (item.kind === "folder") for (const child of (item.previewChildren ?? s.previews.get(item.id) ?? []).slice(0, 3)) targets.set(child.id, child.modifiedAt);
    }
    const away: string[] = [];
    for (const id of s.pending.keys()) if (!targets.has(id)) { away.push(id); s.pending.delete(id); }
    s.targets = targets;
    if (away.length) void port.cancelThumbnails?.({ expectedSessionId: sessionId, entryIds: away }).catch(() => {});
    if (s.timer) clearTimeout(s.timer);
    const send = () => {
      s.timer = undefined;
      const entries = [...s.targets].filter(([id]) => !s.resolved.has(id) && !s.pending.has(id)).map(([entryId, modifiedAt]) => ({ entryId, modifiedAt: modifiedAt ?? null }));
      if (!entries.length || !port.requestThumbnailHandles) return;
      const generation = s.generation; const request = ++s.request; s.sent = true;
      for (const entry of entries) s.pending.set(entry.entryId, request);
      void port.requestThumbnailHandles({ expectedSessionId: sessionId, entries }).then(handles => {
        if (s.generation !== generation) return;
        let changed = false;
        for (const item of handles) if (s.pending.get(item.entryId) === request && s.targets.has(item.entryId) && item.url) { s.resolved.set(item.entryId, item.url); changed = true; }
        for (const entry of entries) if (s.pending.get(entry.entryId) === request) s.pending.delete(entry.entryId);
        if (changed) setThumbnailUrls(new Map(s.resolved));
      }).catch(() => { if (s.generation === generation) for (const entry of entries) if (s.pending.get(entry.entryId) === request) s.pending.delete(entry.entryId); });
    };
    if (!s.sent) send(); else s.timer = setTimeout(send, THUMBNAIL_SCROLL_DEBOUNCE_MS);
  }, [key, sessionId]);
  useEffect(() => () => { if (state.current.timer) clearTimeout(state.current.timer); state.current.generation++; }, [key]);
  return {
    thumbnailUrls: state.current.key === key ? thumbnailUrls : new Map<string, string>(),
    folderPreviews: state.current.key === key ? folderPreviews : new Map<string, DrivePreviewChild[]>(),
    onVisibleEntriesChange,
  };
}
