import { syntheticScrape } from "./libraryScrape";
import type { LibraryPort, LibraryRoot, LibraryWork } from "../../src/domain/library";

const seededWorks: LibraryWork[] = Array.from({ length: 40 }, (_, index) => {
  const n = String(index + 1).padStart(2, "0");
  return { folderId: `lib-work-${n}`, rootId: index < 20 ? "lib-root-a" : "lib-root-b", state: index % 7 === 0 ? "noCode" : index % 6 === 0 ? "unscraped" : "scraped", visible: true, code: index % 7 === 0 ? null : `ABP-${String(100 + index)}`, manualCode: null, title: `影库示例作品 ${n}`, releaseDate: `202${index % 6}-0${index % 9 + 1}-15`, discoveredAtMs: 1_700_000_000_000 + index * 1000 };
});
const actorIds = new Map(seededWorks.slice(0, 16).map((work) => [work.folderId, indexFor(work.folderId) % 2 ? 2 : 1]));
function indexFor(id: string): number { return Number(id.slice(-2)) - 1; }

export function createSyntheticLibrary(accountFor: (sessionId: string) => string): LibraryPort {
  const roots = new Map<string, LibraryRoot[]>();
  const works = new Map<string, LibraryWork[]>();
  const key = (sessionId: string) => accountFor(sessionId);
  return {
    ...syntheticScrape((session) => works.get(key(session)) ?? [], key),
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
      return { added, merged, alreadyIn };
    },
    async rootRemove({ expectedSessionId, rootId }) {
      const account = key(expectedSessionId); roots.set(account, (roots.get(account) ?? []).filter((root) => root.rootId !== rootId));
      works.set(account, (works.get(account) ?? []).filter((work) => work.rootId !== rootId));
    },
    async rootsContains({ expectedSessionId, entryIds }) { const present = new Set((roots.get(key(expectedSessionId)) ?? []).map((root) => root.rootId)); return entryIds.filter((id) => present.has(id)); },
    async worksPage({ expectedSessionId, filter, sort, cursor, limit }) {
      let values = [...(works.get(key(expectedSessionId)) ?? [])];
      if (filter.state === "failed") values = values.filter((work) => work.state === "failed");
      if (filter.state === "unscraped") values = values.filter((work) => work.state === "unscraped" || work.state === "noCode");
      if (filter.actorIds.length) values = values.filter((work) => filter.actorIds.includes(actorIds.get(work.folderId) ?? 0));
      if (filter.seriesId !== null || filter.studioId !== null || filter.labelId !== null || filter.tagIds.length) values = [];
      values.sort((a, b) => {
        const left = sort === "code" ? a.manualCode ?? a.code ?? "" : sort === "title" ? a.title ?? "" : sort === "releaseDate" ? a.releaseDate ?? "" : a.discoveredAtMs;
        const right = sort === "code" ? b.manualCode ?? b.code ?? "" : sort === "title" ? b.title ?? "" : sort === "releaseDate" ? b.releaseDate ?? "" : b.discoveredAtMs;
        const comparison = left < right ? -1 : left > right ? 1 : 0;
        const descending = sort === "added" || sort === "releaseDate";
        return (descending ? -comparison : comparison) || a.folderId.localeCompare(b.folderId);
      });
      const total = values.length; const start = cursor ? Math.max(0, values.findIndex((work) => work.folderId === cursor) + 1) : 0;
      const page = values.slice(start, start + limit);
      return { works: page, total, nextCursor: start + limit < total ? page.at(-1)?.folderId ?? null : null };
    },
    async facets({ expectedSessionId, kind, query, filter }) {
      const count = (works.get(key(expectedSessionId)) ?? []).filter((work) => filter.state === null || work.state === filter.state).length;
      const values = kind === "actor" ? [{ entityId: 1, name: "林澄", count: Math.ceil(count / 2), avatarEntryId: null }, { entityId: 2, name: "周岚", count: Math.floor(count / 2), avatarEntryId: null }] : [];
      return values.filter((value) => !query || value.name.toLocaleLowerCase().includes(query.toLocaleLowerCase()));
    },
    async syncNow({ expectedSessionId }) { return [(works.get(key(expectedSessionId)) ?? []).length, 0]; },
    async setManualCode({ expectedSessionId, folderId, code }) { const work = (works.get(key(expectedSessionId)) ?? []).find((item) => item.folderId === folderId); if (work) {
      work.manualCode = code;
      if (work.state === "noCode" && code) work.state = "unscraped";
    } },
  };
}
