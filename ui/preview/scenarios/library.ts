import { foldLibraryName, type LibraryEntity, type LibraryEntityRef, type LibraryFacetFilter, type LibraryPort, type LibraryRoot, type LibraryWork, type LibraryWorkDetail } from "../../src/domain/library";
import { syntheticScrape } from "./libraryScrape";

const ACTORS = ["桜井みお", "白石ゆな", "七瀬りん", "水野あかり", "橘まどか", "早川しずく", "如月ひな", "藤宮さや", "篠原えま", "小野寺るい", "神崎あおい", "星野まい"];
const SERIES = ["夏の記憶", "放課後シリーズ", "ドキュメント密着", "温泉旅行記", "一日彼女", "初体験"];
const STUDIOS = ["Moonlight", "S-Line", "Aurora", "Prestige Lab", "Kaname", "Blue Room"];
const LABELS = ["Moonlight", "S-Line"];
const TAGS = ["单体作品", "高画质", "剧情", "中文字幕", "制服", "温泉", "独家", "旅行", "企划", "偶像", "4K", "校园", "长腿", "姐姐", "OL", "职场", "恋爱", "纯爱", "第一人称", "超长"];

const seededWorks: LibraryWork[] = Array.from({ length: 40 }, (_, index) => {
  const n = String(index + 1).padStart(2, "0");
  const hasSubtitle = index % 3 !== 0;
  // LIB-R1-1: a long title on some non-asserted works exercises the 2-line clamp
  // so the poster wall really mixes 1-line and 2-line cards while scrolling.
  const title = index % 8 === 1 ? `影库示例作品 ${n}：一段很长很长的标题用来检查换行与两行截断的表现` : `影库示例作品 ${n}`;
  return { folderId: `lib-work-${n}`, rootId: index < 20 ? "lib-root-a" : "lib-root-b", state: index % 7 === 0 ? "noCode" : index % 6 === 0 ? "unscraped" : "scraped", visible: true, code: index % 7 === 0 ? null : `ABP-${String(100 + index)}`, manualCode: null, title: index === 0 ? null : title, folderName: index % 7 === 0 ? `示例片段 ${n}` : `ABP-${100 + index} 示例作品 ${n}`, releaseDate: `202${index % 6}-0${index % 9 + 1}-15`, discoveredAtMs: 1_700_000_000_000 + index * 1000, hasSubtitle, subtitleCount: hasSubtitle ? 1 + (index % 2) : 0 };
});

function indexFor(id: string): number { return Number(id.slice(-2)) - 1; }

interface State {
  tags: Map<number, string>;
  workTags: Map<string, number[]>;
  nextTagId: number;
}

export function createSyntheticLibrary(accountFor: (sessionId: string) => string): LibraryPort {
  const changedHandlers = new Set<(event: import("../../src/domain/library").LibraryChanged) => void>();
  const roots = new Map<string, LibraryRoot[]>();
  const works = new Map<string, LibraryWork[]>();
  const states = new Map<string, State>();
  const key = (sessionId: string) => accountFor(sessionId);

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
    const actorRefs = actorIds(index).map((id) => {
      const actorIndex = id - 101;
      return { entityId: id, name: ACTORS[actorIndex] ?? "", avatarEntryId: actorIndex % 4 === 3 ? null : `lib-avatar-${actorIndex + 1}` };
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

  return {
    ...syntheticScrape((session) => visible(session), key),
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
          entityId, kind: "tag" as const, name,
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
        values = ACTORS.map((name, index) => ({
          entityId: 101 + index, kind: "actor" as const, name,
          count: visible(expectedSessionId).filter((work) => actorIds(indexFor(work.folderId)).includes(101 + index)).length,
          avatarEntryId: index % 4 === 3 ? null : `lib-avatar-${index + 1}`,
          recentFolderIds: [],
        }));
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
          entityId, kind: "tag" as const, name,
          count: visible(expectedSessionId).filter((work) => (data.workTags.get(work.folderId) ?? []).includes(entityId)).length,
          avatarEntryId: null, recentFolderIds: [],
        }));
      }
      const foldedQuery = foldLibraryName(query ?? "");
      values = values.filter((value) => value.count > 0 && (!foldedQuery || foldLibraryName(value.name).includes(foldedQuery)));
      values.sort((a, b) => sort === "name" ? a.name.localeCompare(b.name) : b.count - a.count || a.name.localeCompare(b.name));
      const start = cursor ? Math.max(0, values.findIndex((item) => String(item.entityId) === cursor) + 1) : 0;
      const page = values.slice(start, start + (limit ?? 200));
      return { items: page, nextCursor: start + (limit ?? 200) < values.length ? String(page.at(-1)?.entityId ?? "") : null, total: cursor ? null : values.length };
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
    async syncNow({ expectedSessionId }) { window.setTimeout(() => changedHandlers.forEach((handler) => handler({ sessionId: expectedSessionId, outcome: "ok", discovered: visible(expectedSessionId).length, added: 0, rowsWritten: visible(expectedSessionId).length })), 0); },
    async onLibraryChanged(handler) { changedHandlers.add(handler); return () => changedHandlers.delete(handler); },
    async setManualCode({ expectedSessionId, folderId, code }) { const work = (works.get(key(expectedSessionId)) ?? []).find((item) => item.folderId === folderId); if (work) {
      work.manualCode = code;
      if (work.state === "noCode" && code) work.state = "unscraped";
    } },
  };
}
