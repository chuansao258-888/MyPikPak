import type { SearchIndexStatus, SearchPort } from "../../src/features/search";
import { driveFixtures } from "../fixtures/drive";

export type PreviewSearchPhase = "active" | "partial" | "building" | "failed" | "notbuilt";

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

const ALL_FILTERS = ["starred", "audio", "image", "video", "folder", "shared", "uploaded"] as const;

function ancestorsOf(account: string, parentId: string | null, rows = driveFixtures): { locationLabel: string; ancestorIds: string[] } {
  const chain: string[] = [];
  const ancestorIds: string[] = [];
  let cursor = parentId;
  while (cursor) {
    const row = rows.find((item) => item.account === account && item.entry.id === cursor);
    if (!row) break;
    chain.unshift(row.entry.name);
    ancestorIds.unshift(row.entry.id);
    cursor = row.parent;
  }
  return { locationLabel: ["全部文件", ...chain].join(" / "), ancestorIds };
}

function nextSuggestedName(name: string, kind: "file" | "folder", occupied: ReadonlySet<string>): string | null {
  const extIndex = kind === "file" ? name.lastIndexOf(".") : -1;
  const stem = extIndex > 0 ? name.slice(0, extIndex) : name;
  const ext = extIndex > 0 ? name.slice(extIndex) : "";
  const match = /^(.*)\((\d+)\)$/.exec(stem);
  const base = match ? match[1]! : stem;
  let n = match ? Number(match[2]) + 1 : 1;
  for (let attempt = 0; attempt < 100; attempt += 1, n += 1) {
    const candidate = `${base}(${n})${ext}`;
    if (!occupied.has(candidate)) return candidate;
  }
  return null;
}

export function createSyntheticSearch(
  accountFor: (expectedSessionId: string) => string,
  initialPhase: PreviewSearchPhase,
  /** R63-3 preview knob: hold the query so the search loading state can be observed. */
  queryDelayMs = 30,
  records = driveFixtures,
) {
  let phase: PreviewSearchPhase = initialPhase;
  let history: string[] = [];
  const calls = { query: 0, status: 0, rebuild: 0, cancel: 0 };
  const coverage = () => phase === "partial" || phase === "building"
    ? { source: "local" as const, completeness: "partial" as const, reason: phase === "partial" ? "limit" as const : null }
    : { source: "local" as const, completeness: "complete" as const, reason: null };
  const status = (): SearchIndexStatus => {
    calls.status += 1;
    switch (phase) {
      case "active":
      case "partial":
        return {
          phase: "active", generation: 1, coverage: coverage(),
          scannedDirectories: 6, indexedEntries: 24, supportedFilters: [...ALL_FILTERS], lastError: null,
        };
      case "building":
        return {
          phase: "building", generation: 2, coverage: coverage(),
          scannedDirectories: 2, indexedEntries: 9, supportedFilters: [...ALL_FILTERS], lastError: null,
        };
      case "failed":
        return {
          phase: "failed", generation: 2, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 1, indexedEntries: 0, supportedFilters: [...ALL_FILTERS], lastError: "network_failed",
        };
      default:
        return {
          phase: "not_built", generation: null, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 0, indexedEntries: 0, supportedFilters: [...ALL_FILTERS], lastError: null,
        };
    }
  };

  const searchPort: SearchPort = {
    async query(input) {
      calls.query += 1;
      const account = accountFor(input.expectedSessionId);
      await wait(queryDelayMs);
      const keyword = input.keyword.trim();
      if (!keyword) throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      if (phase !== "active" && phase !== "partial" && phase !== "building") {
        return { items: [], nextCursor: null, coverage: { source: "none", completeness: "none", reason: null } };
      }
      const needle = keyword.toLowerCase();
      const rows = records.filter((record) => record.account === account);
      const hits = rows
        .filter((record) => record.entry.name.toLowerCase().includes(needle))
        .filter((record) => {
          switch (input.filter) {
            case "folder": return record.entry.kind === "folder";
            case "video": return record.entry.category === "video";
            case "audio": return record.entry.category === "audio";
            case "image": return record.entry.category === "image";
            case "starred": return record.entry.starred;
            default: return true;
          }
        })
        .sort((a, b) => (b.entry.modifiedAt ?? "").localeCompare(a.entry.modifiedAt ?? ""));
      const start = input.cursor ? Number(input.cursor) : 0;
      const width = 6;
      const mapped = hits.slice(start, start + width).map((record) => {
        const index = record.entry.name.toLowerCase().indexOf(needle);
        return {
          id: record.entry.id,
          name: record.entry.name,
          kind: record.entry.kind,
          category: record.entry.category,
          sizeBytes: record.entry.sizeBytes,
          modifiedAt: record.entry.modifiedAt,
          starred: record.entry.starred,
          parentId: record.parent,
          ...ancestorsOf(account, record.parent, rows),
          matchedRanges: index >= 0 ? [{ start: index, end: index + needle.length }] : [],
        };
      });
      // History records submitted keywords only, deduped and account-scoped.
      history = [keyword, ...history.filter((item) => item !== keyword)].slice(0, 20);
      return {
        items: mapped,
        nextCursor: start + width < hits.length ? String(start + width) : null,
        coverage: coverage(),
        sortApplied: true,
      };
    },
    async historyList(input) {
      accountFor(input.expectedSessionId);
      await wait(10);
      return [...history];
    },
    async historyRemove(input) {
      accountFor(input.expectedSessionId);
      history = history.filter((item) => item !== input.keyword);
      return [...history];
    },
    async historyClear(input) {
      accountFor(input.expectedSessionId);
      history = [];
      return [];
    },
    async indexStatus(input) {
      accountFor(input.expectedSessionId);
      await wait(10);
      return status();
    },
    async rebuild(input) {
      accountFor(input.expectedSessionId);
      calls.rebuild += 1;
      phase = "building";
      return status();
    },
    async cancelRebuild(input) {
      accountFor(input.expectedSessionId);
      calls.cancel += 1;
      if (phase === "building") phase = "failed";
      return status();
    },
    async siblingNames(input) {
      const account = accountFor(input.expectedSessionId);
      await wait(10);
      const rows = records.filter((row) => row.account === account);
      return input.entryIds.flatMap((entryId) => {
        const row = rows.find((candidate) => candidate.entry.id === entryId);
        if (!row) return [];
        return [{
          entryId,
          parentId: row.parent,
          siblingNames: rows
            .filter((candidate) => candidate.parent === row.parent && candidate.entry.id !== entryId)
            .map((candidate) => candidate.entry.name),
        }];
      });
    },
    async namesTaken(input) {
      const account = accountFor(input.expectedSessionId);
      const lc125Conflict = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("lc125Conflict") === "1";
      await wait(lc125Conflict ? 350 : 10);
      if (lc125Conflict) {
        return {
          parentId: input.parentId,
          items: input.items.map((item, idx) => ({
            taken: idx === 0,
            takenBy: idx === 0 ? "lc125-taken" : null,
            suggestedName: item.name,
          })),
        };
      }
      const rows = records.filter((row) => row.account === account);
      const excluded = input.renameEntryId ? rows.find((row) => row.entry.id === input.renameEntryId) : undefined;
      const parentId = excluded ? excluded.parent : input.parentId;
      const siblings = rows.filter((row) => row.parent === parentId && row.entry.id !== input.renameEntryId);
      return {
        parentId,
        items: input.items.map((item) => {
          const takenRow = siblings.find((row) => row.entry.kind === item.kind && row.entry.name === item.name);
          const occupied = new Set(siblings.filter((row) => row.entry.kind === item.kind).map((row) => row.entry.name));
          return {
            taken: Boolean(takenRow),
            takenBy: takenRow ? takenRow.entry.id : null,
            suggestedName: nextSuggestedName(item.name, item.kind, occupied),
          };
        }),
      };
    },
  };
  return { searchPort, calls, historyOf: () => [...history] };
}
