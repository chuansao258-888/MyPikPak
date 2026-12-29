import { foldLibraryName, type LibraryActorPhotoProgress, type LibraryEntity, type LibraryEntityRef, type LibraryFacetFilter, type LibraryPort, type LibraryRoot, type LibraryTagGroup, type LibraryWork, type LibraryWorkDetail } from "../../src/domain/library";
import { syntheticScrape, type SyntheticSubtitleHooks } from "./libraryScrape";
import { syntheticOrganize, type SyntheticOrganizeMode } from "./libraryOrganize";
import { scrapeStatePort } from "./scrapeStates";
import type { PreviewSwitches } from "./switches";

const ACTORS = ["桜井みお", "白石ゆな", "七瀬りん", "水野あかり", "橘まどか", "早川しずく", "如月ひな", "藤宮さや", "篠原えま", "小野寺るい", "神崎あおい", "星野まい"];
const SERIES = ["夏の記憶", "放課後シリーズ", "ドキュメント密着", "温泉旅行記", "一日彼女", "初体験"];
const STUDIOS = ["Moonlight", "S-Line", "Aurora", "Prestige Lab", "Kaname", "Blue Room"];
const LABELS = ["Moonlight", "S-Line"];
const TAGS = ["单体作品", "高画质", "剧情", "中文字幕", "制服", "温泉", "独家", "旅行", "企划", "偶像", "4K", "美食", "长腿", "姐姐", "OL", "职场", "恋爱", "纯爱", "第一人称", "超长"];
const TAG_GROUPS: Record<string, LibraryTagGroup> = {
  "单体作品": "kind",
  "剧情": "kind",
  "高画质": "medium",
  "中文字幕": "medium",
  "4K": "medium",
  "制服": "costume",
  "温泉": "theme",
  "旅行": "theme",
  "企划": "theme",
  "美食": "theme",
  "职场": "theme",
  "恋爱": "theme",
  "纯爱": "theme",
  "偶像": "character",
  "姐姐": "character",
  "OL": "character",
  "长腿": "body",
  "第一人称": "play",
};
const tagGroup = (name: string): LibraryTagGroup | null => TAG_GROUPS[name] ?? null;

export const LIBRARY_WORKS = 40;

const seedWorks = (count: number): LibraryWork[] => Array.from({ length: count }, (_, index) => {
  const n = String(index + 1).padStart(2, "0");
  const hasSubtitle = index % 3 !== 0;
  // LIB-R1-1: a long title on some non-asserted works exercises the 2-line clamp
  // so the poster wall really mixes 1-line and 2-line cards while scrolling.
  const title = index % 8 === 1 ? `影库示例作品 ${n}：一段很长很长的标题用来检查换行与两行截断的表现` : `影库示例作品 ${n}`;
  return { folderId: `lib-work-${n}`, rootId: index < 20 ? "lib-root-a" : "lib-root-b", state: index % 7 === 0 ? "noCode" : index % 6 === 0 ? "unscraped" : "scraped", visible: true, code: index % 7 === 0 ? null : `ABP-${String(100 + index)}`, manualCode: null, title: index === 0 ? null : title, folderName: index % 7 === 0 ? `示例片段 ${n}` : `ABP-${100 + index} 示例作品 ${n}`, releaseDate: `202${index % 6}-0${index % 9 + 1}-15`, discoveredAtMs: 1_700_000_000_000 + index * 1000, hasSubtitle, subtitleCount: hasSubtitle ? 1 + (index % 2) : 0 };
});

function indexFor(id: string): number { return Number(id.slice(id.lastIndexOf("-") + 1)) - 1; }

interface State {
  tags: Map<number, string>;
  workTags: Map<string, number[]>;
  nextTagId: number;
}

interface ActorPhotoState {
  photos: Map<number, number>;
  none: Set<number>;
  jobs: number;
  running: { jobId: string; requestId: string; total: number; cancel: () => void } | null;
}

/** The host ends the request on the wire before it answers a cancel with its last event. */
const ACTOR_PHOTO_STOP_DELAY_MS = 120;

export interface SyntheticLibraryOptions {
  scrape?: PreviewSwitches["scrape"];
  site?: PreviewSwitches["site"];
  works?: number;
  actorPhotoDelayMs?: number;
  actorPhotos?: "closed" | "failed";
  scrapeStepDelayMs?: number;
  scrapeLastCovers?: boolean;
  organizeStepDelayMs?: number;
  organizeGroups?: number;
  organizeMode?: SyntheticOrganizeMode;
  subtitleHooks?: SyntheticSubtitleHooks;
}

const actorAvatar = (index: number) => index % 4 === 3 ? null : `lib-avatar-${index + 1}`;

function actorPhotoDataUrl(entityId: number, photoAt: number): string {
  const hue = (entityId * 37 + photoAt % 360) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="0 0 200 200"><rect width="200" height="200" fill="hsl(${hue}, 45%, 82%)"/><circle cx="100" cy="88" r="52" fill="hsl(${(hue + 40) % 360}, 55%, 52%)"/><rect x="42" y="144" width="116" height="56" rx="28" fill="hsl(${(hue + 80) % 360}, 50%, 44%)"/></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function candidatePictureDataUrl(color: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="336" height="224"><rect width="336" height="224" fill="${color}"/></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

export function createSyntheticLibrary(accountFor: (sessionId: string) => string, options: SyntheticLibraryOptions = {}): LibraryPort {
  const seededWorks = seedWorks(options.works ?? LIBRARY_WORKS);
  const changedHandlers = new Set<(event: import("../../src/domain/library").LibraryChanged) => void>();
  const roots = new Map<string, LibraryRoot[]>();
  const works = new Map<string, LibraryWork[]>();
  const states = new Map<string, State>();
  const photoStates = new Map<string, ActorPhotoState>();
  const photoHandlers = new Set<(event: LibraryActorPhotoProgress) => void>();
  const key = (sessionId: string) => accountFor(sessionId);

  function photoState(sessionId: string): ActorPhotoState {
    const account = key(sessionId);
    let value = photoStates.get(account);
    if (!value) {
      value = {
        photos: new Map([[101, 1_700_000_001_000], [102, 1_700_000_002_000]]),
        none: new Set(),
        jobs: 0,
        running: null,
      };
      photoStates.set(account, value);
    }
    return value;
  }

  function actorEntity(sessionId: string, index: number, count: number): LibraryEntity {
    const entityId = 101 + index;
    return {
      entityId, kind: "actor", name: ACTORS[index] ?? "", count,
      avatarEntryId: actorAvatar(index),
      photoAt: photoState(sessionId).photos.get(entityId) ?? null,
      recentFolderIds: [],
    };
  }

  function missingPhotoIds(sessionId: string): number[] {
    const state = photoState(sessionId);
    const visibleWorks = visible(sessionId);
    const missing: number[] = [];
    ACTORS.forEach((_name, index) => {
      const entityId = 101 + index;
      const count = visibleWorks.filter((work) => actorIds(indexFor(work.folderId)).includes(entityId)).length;
      if (count <= 0) return;
      if (actorAvatar(index) !== null) return;
      if (state.photos.has(entityId) || state.none.has(entityId)) return;
      missing.push(entityId);
    });
    return missing;
  }

  function visible(sessionId: string): LibraryWork[] {
    return works.get(key(sessionId)) ?? [];
  }

  function state(sessionId: string): State {
    const account = key(sessionId);
    let value = states.get(account);
    if (!value) {
      const tags = new Map<number, string>(TAGS.map((name, index) => [501 + index, name]));
      const workTags = new Map<string, number[]>();
      visible(sessionId).forEach((work, index) => {
        const ids = index === 4
          ? TAGS.map((_, k) => 501 + k)
          : Array.from({ length: 2 + (index % 3) }, (_, k) => 501 + ((index + k) % TAGS.length));
        workTags.set(work.folderId, ids);
      });
      value = { tags, workTags, nextTagId: 601 };
      states.set(account, value);
    }
    return value;
  }

  function actorIds(index: number): number[] {
    return index % 5 === 0 ? [101 + (index % 12), 101 + ((index + 4) % 12)] : [101 + (index % 12)];
  }

  function seriesId(index: number): number { return 201 + (index % SERIES.length); }
  function studioId(index: number): number { return 301 + (index % STUDIOS.length); }
  function labelId(index: number): number { return 401 + (index % LABELS.length); }

  function workIds(sessionId: string, filter: LibraryFacetFilter): string[] {
    const data = state(sessionId);
    return visible(sessionId).filter((work) => {
      const index = indexFor(work.folderId);
      const words = filter.query.trim().toLowerCase().split(/\s+/).filter(Boolean).slice(0, 5);
      const code = `${work.manualCode ?? ""} ${work.code ?? ""}`.toLowerCase().replace(/[-_\s]/g, "");
      const names = actorIds(index).map((id) => ACTORS[id - 101] ?? "");
      const text = [work.title, work.folderName, ...names].join(" ").toLowerCase();
      if (!words.every((word) => code.includes(word.replace(/[-_\s]/g, "")) || text.includes(word))) return false;
      if (filter.state === "failed" && work.state !== "failed") return false;
      if (filter.state === "unscraped" && work.state !== "unscraped") return false;
      if (filter.subtitle === true && !work.hasSubtitle) return false;
      if (filter.subtitle === false && work.hasSubtitle) return false;
      if (filter.actorIds.length && !filter.actorIds.every((id) => actorIds(index).includes(id))) return false;
      if (filter.tagIds.length) {
        const tags = data.workTags.get(work.folderId) ?? [];
        if (!filter.tagIds.every((id) => tags.includes(id))) return false;
      }
      if (filter.directorIds.length && !filter.directorIds.every((id) => id === 701)) return false;
      if (filter.seriesId !== null && seriesId(index) !== filter.seriesId) return false;
      if (filter.studioId !== null && studioId(index) !== filter.studioId) return false;
      if (filter.labelId !== null && labelId(index) !== filter.labelId) return false;
      return true;
    }).map((work) => work.folderId);
  }

  function tagCounts(sessionId: string, folders: string[]): Array<{ entityId: number; name: string; workCount: number }> {
    const data = state(sessionId);
    const result = new Map<number, { entityId: number; name: string; workCount: number }>();
    for (const folder of folders) {
      for (const id of data.workTags.get(folder) ?? []) {
        const entry = result.get(id) ?? { entityId: id, name: data.tags.get(id) ?? "", workCount: 0 };
        entry.workCount += 1;
        result.set(id, entry);
      }
    }
    return [...result.values()];
  }

  function workDetailFor(expectedSessionId: string, folderId: string): LibraryWorkDetail {
    const work = visible(expectedSessionId).find((item) => item.folderId === folderId);
    if (!work) throw new Error("not_found");
    const index = indexFor(folderId);
    const data = state(expectedSessionId);
    const ref = (id: number, name: string): LibraryEntityRef => ({ entityId: id, name, avatarEntryId: null });
    const photos = photoState(expectedSessionId).photos;
    const actorRefs = actorIds(index).map((id) => {
      const actorIndex = id - 101;
      return {
        entityId: id, name: ACTORS[actorIndex] ?? "", avatarEntryId: actorAvatar(actorIndex),
        photoAt: photos.get(id) ?? null,
      };
    });
    return {
      folderId,
      code: work.code,
      manualCode: work.manualCode,
      title: work.title,
      originalTitle: work.title ? `${work.title}（原题）` : null,
      releaseDate: work.releaseDate,
      runtimeMin: 120 + (index % 5) * 6,
      rating: 4 + (index % 10) / 10,
      plot: "离线预览中的示例简介。",
      source: work.state === "scraped" ? "dmm" : null,
      state: work.state,
      actors: actorRefs,
      directors: [ref(701, "監督示例")],
      tags: (data.workTags.get(folderId) ?? []).map((id) => ref(id, data.tags.get(id) ?? "")),
      series: ref(seriesId(index), SERIES[seriesId(index) - 201] ?? ""),
      studio: ref(studioId(index), STUDIOS[studioId(index) - 301] ?? ""),
      label: ref(labelId(index), LABELS[labelId(index) - 401] ?? ""),
    };
  }

  const port: LibraryPort = {
    ...syntheticScrape((session) => visible(session), key, options.scrapeStepDelayMs, options.scrapeLastCovers, options.subtitleHooks),
    ...syntheticOrganize(key, options),
    async candidatePictures({ expectedSessionId, jobId }) {
      key(expectedSessionId);
      void jobId;
      return {
        pictures: [
          { candidateId: "one", url: candidatePictureDataUrl("#c73d5a") },
          { candidateId: "two", url: null },
        ],
      };
    },
    async workLength({ expectedSessionId }) {
      key(expectedSessionId);
      return { minutes: 121 };
    },
    async siteOpen() { return { passed: false }; },
    async siteForget() {},
    async siteState() { return { known: false, needed: false }; },
    async rootsList({ expectedSessionId }) { return [...(roots.get(key(expectedSessionId)) ?? [])]; },
    async rootsImport({ expectedSessionId, folderIds, contentKind }) {
      const account = key(expectedSessionId); const values = roots.get(account) ?? [];
      let added = 0; let merged = 0; let alreadyIn = 0;
      for (const rootId of folderIds) {
        if (values.some((root) => root.rootId === rootId)) { alreadyIn += 1; continue; }
        values.push({ rootId, contentKind, addedAtMs: Date.now() }); added += 1;
        if (rootId === "lib-root-a") merged += 1;
      }
      roots.set(account, values);
      const ids = new Set(values.map((root) => root.rootId));
      works.set(account, seededWorks.filter((work) => ids.has(work.rootId)).map((work) => ({ ...work })));
      states.delete(account);
      window.setTimeout(() => changedHandlers.forEach((handler) => handler({ sessionId: expectedSessionId, outcome: "ok", discovered: visible(expectedSessionId).length, added, rowsWritten: visible(expectedSessionId).length })), 750);
      return { added, merged, alreadyIn };
    },
    async rootsMergeCount({ expectedSessionId, folderIds }) {
      const current = roots.get(key(expectedSessionId)) ?? [];
      return folderIds.filter((id) => current.some((root) => root.rootId !== id && id === "lib-root-a")).length;
    },
    async rootRemove({ expectedSessionId, rootId }) {
      const account = key(expectedSessionId); roots.set(account, (roots.get(account) ?? []).filter((root) => root.rootId !== rootId));
      works.set(account, (works.get(account) ?? []).filter((work) => work.rootId !== rootId));
      states.delete(account);
    },
    async rootsContains({ expectedSessionId, entryIds }) { const present = new Set((roots.get(key(expectedSessionId)) ?? []).map((root) => root.rootId)); return entryIds.filter((id) => present.has(id)); },
    async worksPage({ expectedSessionId, filter, sort, cursor, limit }) {
      const byId = new Map(visible(expectedSessionId).map((work) => [work.folderId, work]));
      let values = workIds(expectedSessionId, filter).map((id) => byId.get(id)!).filter(Boolean);
      values.sort((a, b) => {
        const left = sort === "code" ? a.manualCode ?? a.code ?? "" : sort === "title" ? a.title ?? "" : sort === "releaseDate" ? a.releaseDate ?? "" : a.discoveredAtMs;
        const right = sort === "code" ? b.manualCode ?? b.code ?? "" : sort === "title" ? b.title ?? "" : sort === "releaseDate" ? b.releaseDate ?? "" : b.discoveredAtMs;
        const comparison = left < right ? -1 : left > right ? 1 : 0;
        const descending = sort === "added" || sort === "releaseDate";
        return (descending ? -comparison : comparison) || a.folderId.localeCompare(b.folderId);
      });
      const total = values.length; const start = cursor ? Math.max(0, values.findIndex((work) => work.folderId === cursor) + 1) : 0;
      const page = values.slice(start, start + limit);
      return { works: page, total: cursor ? null : total, nextCursor: start + limit < total ? page.at(-1)?.folderId ?? null : null };
    },
    async facets({ expectedSessionId, kind, query, filter, limit }) {
      const folderIds = new Set(workIds(expectedSessionId, { ...filter, ...(kind === "actor" ? { actorIds: [] } : kind === "tag" ? { tagIds: [] } : kind === "director" ? { directorIds: [] } : kind === "series" ? { seriesId: null } : kind === "studio" ? { studioId: null } : kind === "label" ? { labelId: null } : {}) }));
      const fold = foldLibraryName(query ?? "");
      let values: LibraryEntity[] = [];
      if (kind === "actor") {
        values = ACTORS.map((name, index) => ({
          entityId: 101 + index,
          kind: "actor" as const,
          name,
          count: [...folderIds].filter((folder) => actorIds(indexFor(folder)).includes(101 + index)).length,
          avatarEntryId: index % 4 === 3 ? null : `lib-avatar-${index + 1}`,
          recentFolderIds: [],
        }));
      } else if (kind === "series") {
        values = SERIES.map((name, index) => ({
          entityId: 201 + index, kind: "series" as const, name,
          count: [...folderIds].filter((folder) => seriesId(indexFor(folder)) === 201 + index).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      } else if (kind === "studio") {
        values = STUDIOS.map((name, index) => ({
          entityId: 301 + index, kind: "studio" as const, name,
          count: [...folderIds].filter((folder) => studioId(indexFor(folder)) === 301 + index).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      } else if (kind === "label") {
        values = LABELS.map((name, index) => ({
          entityId: 401 + index, kind: "label" as const, name,
          count: [...folderIds].filter((folder) => labelId(indexFor(folder)) === 401 + index).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      } else if (kind === "director") {
        values = [{ entityId: 701, kind: "director" as const, name: "監督示例", count: folderIds.size, avatarEntryId: null, recentFolderIds: [] }];
      } else if (kind === "tag") {
        const data = state(expectedSessionId);
        values = [...data.tags.entries()].map(([entityId, name]) => ({
          entityId, kind: "tag" as const, name, group: tagGroup(name),
          count: [...folderIds].filter((folder) => (data.workTags.get(folder) ?? []).includes(entityId)).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      }
      return values
        .filter((value) => value.count > 0)
        .filter((value) => !fold || foldLibraryName(value.name).includes(fold))
        .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
        .slice(0, limit);
    },
    async entitiesPage({ expectedSessionId, kind, sort, query, cursor, limit }) {
      let values: LibraryEntity[] = [];
      if (kind === "actor") {
        values = ACTORS.map((_name, index) => {
          const count = visible(expectedSessionId).filter((work) => actorIds(indexFor(work.folderId)).includes(101 + index)).length;
          return actorEntity(expectedSessionId, index, count);
        });
      } else if (kind === "series" || kind === "studio") {
        const names = kind === "series" ? SERIES : STUDIOS;
        const base = kind === "series" ? 201 : 301;
        values = names.map((name, index) => {
          const matching = visible(expectedSessionId)
            .filter((work) => (kind === "series" ? seriesId(indexFor(work.folderId)) : studioId(indexFor(work.folderId))) === base + index)
            .sort((a, b) => b.discoveredAtMs - a.discoveredAtMs);
          return {
            entityId: base + index, kind, name, count: matching.length, avatarEntryId: null,
            recentFolderIds: matching.slice(0, 3).map((work) => work.folderId),
          };
        });
      } else if (kind === "tag") {
        const data = state(expectedSessionId);
        values = [...data.tags.entries()].map(([entityId, name]) => ({
          entityId, kind: "tag" as const, name, group: tagGroup(name),
          count: visible(expectedSessionId).filter((work) => (data.workTags.get(work.folderId) ?? []).includes(entityId)).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      }
      const foldedQuery = foldLibraryName(query ?? "");
      values = values.filter((value) => value.count > 0 && (!foldedQuery || foldLibraryName(value.name).includes(foldedQuery)));
      values.sort((a, b) => sort === "name" ? a.name.localeCompare(b.name) : b.count - a.count || a.name.localeCompare(b.name));
      const start = cursor ? Math.max(0, values.findIndex((item) => String(item.entityId) === cursor) + 1) : 0;
      const page = values.slice(start, start + (limit ?? 200));
      return {
        items: page,
        nextCursor: start + (limit ?? 200) < values.length ? String(page.at(-1)?.entityId ?? "") : null,
        total: cursor ? null : values.length,
        missingPhotos: kind === "actor" && !cursor && !foldedQuery ? missingPhotoIds(expectedSessionId).length : null,
      };
    },
    async workDetail({ expectedSessionId, folderId }) {
      return workDetailFor(expectedSessionId, folderId);
    },
    async workDetails({ expectedSessionId, folderIds }) {
      return folderIds.flatMap((folderId) => {
        try { return [workDetailFor(expectedSessionId, folderId)]; } catch { return []; }
      });
    },
    async tagsEdit({ expectedSessionId, folderIds, add, remove }) {
      const data = state(expectedSessionId);
      const byFold = new Map([...data.tags.entries()].map(([id, name]) => [foldLibraryName(name), id]));
      for (const folder of folderIds) {
        if (!visible(expectedSessionId).some((work) => work.folderId === folder)) throw new Error("not_found");
        const list = [...(data.workTags.get(folder) ?? [])];
        for (const raw of add) {
          const name = raw.trim();
          const fold = foldLibraryName(name);
          if (!fold) continue;
          let id = byFold.get(fold);
          if (!id) {
            id = data.nextTagId++;
            data.tags.set(id, name);
            byFold.set(fold, id);
          }
          if (!list.includes(id)) list.push(id);
        }
        const current = new Set(list);
        for (const id of remove) current.delete(id);
        data.workTags.set(folder, [...current]);
      }
      return { tags: tagCounts(expectedSessionId, folderIds), opIds: ["preview-nfo"] };
    },
    async tagRename({ expectedSessionId, entityId, name, confirmMerge }) {
      const data = state(expectedSessionId);
      if (!data.tags.has(entityId)) throw new Error("not_found");
      if (typeof window !== "undefined" && new URLSearchParams(window.location.search).get("lc125FailTagRename") === "1") {
        await new Promise((resolve) => window.setTimeout(resolve, 250));
        throw { code: "rate_limited", messageKey: "ipc.rate_limited" };
      }
      const targetId = [...data.tags.entries()].find(([id, tag]) => id !== entityId && foldLibraryName(tag) === foldLibraryName(name))?.[0];
      if (targetId !== undefined && !confirmMerge) {
        const workCount = visible(expectedSessionId).filter((work) => (data.workTags.get(work.folderId) ?? []).includes(targetId)).length;
        return { mergeRequired: { targetEntityId: targetId, targetName: data.tags.get(targetId) ?? name, targetWorkCount: workCount }, affectedWorks: 0, opIds: [] };
      }
      const affected = visible(expectedSessionId).filter((work) => (data.workTags.get(work.folderId) ?? []).includes(entityId)).length;
      if (targetId !== undefined) {
        for (const [folder, list] of data.workTags) {
          data.workTags.set(folder, [...new Set(list.map((id) => id === entityId ? targetId : id))]);
        }
        data.tags.delete(entityId);
      } else {
        data.tags.set(entityId, name.trim());
      }
      return { mergeRequired: null, affectedWorks: affected, opIds: ["preview-nfo"] };
    },
    async tagDelete({ expectedSessionId, entityId }) {
      const data = state(expectedSessionId);
      if (!data.tags.has(entityId)) throw new Error("not_found");
      const affected = visible(expectedSessionId).filter((work) => (data.workTags.get(work.folderId) ?? []).includes(entityId)).length;
      for (const [folder, list] of data.workTags) {
        data.workTags.set(folder, list.filter((id) => id !== entityId));
      }
      data.tags.delete(entityId);
      return { affectedWorks: affected, opIds: ["preview-nfo"] };
    },
    async syncNow({ expectedSessionId }) {
      // Nothing indexed yet: an immediate "changed" would mask a failed first read with a second, successful empty reload.
      if (visible(expectedSessionId).length === 0) return;
      window.setTimeout(() => changedHandlers.forEach((handler) => handler({ sessionId: expectedSessionId, outcome: "ok", discovered: visible(expectedSessionId).length, added: 0, rowsWritten: visible(expectedSessionId).length })), 0);
    },
    async onLibraryChanged(handler) { changedHandlers.add(handler); return () => changedHandlers.delete(handler); },
    async onActorPhotosProgress(handler) { photoHandlers.add(handler); return () => photoHandlers.delete(handler); },
    async actorPhotoUrls({ expectedSessionId, entityIds }) {
      const photos = photoState(expectedSessionId).photos;
      return entityIds.flatMap((entityId) => {
        const photoAt = photos.get(entityId);
        return photoAt === undefined ? [] : [{ entityId, url: actorPhotoDataUrl(entityId, photoAt) }];
      });
    },
    // Same rules as crates/core/src/library/photos: one run per session, every photo named once, a last event after a cancel.
    async actorPhotosStart({ expectedSessionId, requestId }) {
      const state = photoState(expectedSessionId);
      if (state.running) {
        if (state.running.requestId === requestId) return { jobId: state.running.jobId, total: state.running.total };
        throw { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" };
      }
      const missing = missingPhotoIds(expectedSessionId);
      const jobId = `actor-photo-job-${++state.jobs}`;
      const total = missing.length;
      const delay = options.actorPhotoDelayMs && options.actorPhotoDelayMs > 0 ? options.actorPhotoDelayMs : 240;
      const mode = options.actorPhotos ?? "normal";
      const timers: ReturnType<typeof setTimeout>[] = [];
      const pending: { entityId: number; photoAt: number }[] = [];
      let done = 0;
      let found = 0;
      let none = 0;
      const emit = (stateName: LibraryActorPhotoProgress["state"], javdbClosed = false) => {
        if (stateName !== "running") state.running = null;
        const event: LibraryActorPhotoProgress = {
          sessionId: expectedSessionId, jobId, done, total, found, later: total - found - none,
          remaining: total - found, javdbClosed, state: stateName, changed: pending.splice(0),
        };
        for (const handler of photoHandlers) handler(event);
      };
      state.running = {
        jobId, requestId, total,
        cancel: () => {
          for (const timer of timers.splice(0)) clearTimeout(timer);
          timers.push(setTimeout(() => emit("stopped"), ACTOR_PHOTO_STOP_DELAY_MS));
        },
      };
      if (total === 0) timers.push(setTimeout(() => emit("done"), 0));
      missing.forEach((entityId, step) => {
        timers.push(setTimeout(() => {
          done = step + 1;
          if (mode === "failed") {
            for (const timer of timers.splice(0)) clearTimeout(timer);
            emit("failed");
            return;
          }
          const final = step === total - 1;
          const givesPhoto = mode === "normal" ? !final || total === 1 : step === 0;
          if (givesPhoto) {
            const photoAt = 1_700_100_000_000 + state.jobs * 1000 + step;
            state.photos.set(entityId, photoAt);
            pending.push({ entityId, photoAt });
            found += 1;
          } else if (mode === "normal") {
            state.none.add(entityId);
            none += 1;
          }
          emit(final ? "done" : "running", final && mode === "closed");
        }, delay * (step + 1)));
      });
      return { jobId, total };
    },
    async actorPhotosCancel({ expectedSessionId, jobId }) {
      const state = photoState(expectedSessionId);
      if (state.running?.jobId === jobId) state.running.cancel();
    },
    async setManualCode({ expectedSessionId, folderId, code }) {
      const normalized = code === null ? null : code.trim();
      // LC-40: mirror the core validation so the preview shows the inline refusal.
      if (normalized && (normalized.length > 40 || /[\\/\u0000-\u001f\u007f]/.test(normalized) || !/[A-Za-z0-9]/.test(normalized))) {
        throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      }
      const work = (works.get(key(expectedSessionId)) ?? []).find((item) => item.folderId === folderId);
      if (work) {
        work.manualCode = normalized || null;
        if (work.state === "noCode" && work.manualCode) work.state = "unscraped";
      }
    },
  };
  return options.scrape ? scrapeStatePort(port, options.scrape, options.site) : port;
}
