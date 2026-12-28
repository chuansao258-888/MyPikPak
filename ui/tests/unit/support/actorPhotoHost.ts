import { vi } from "vitest";
import type { LibraryActorPhotoProgress, LibraryActorPhotoState, LibraryEntity, LibraryPort } from "../../../src/domain/library";

/** A host with the rules of crates/core/src/library/photos: one run per session, an own count of the
 *  missing actors, every change sent once, a final event after a cancel, a conflict while a run is open. */
export function actorPhotoHost(names: Record<number, string>) {
  const photos = new Map<number, number>();
  const none = new Set<number>();
  const handlers = new Set<(event: LibraryActorPhotoProgress) => void>();
  let jobs = 0;
  let clock = 900;
  let active: { jobId: string; total: number; done: number; found: number; none: number; pending: { entityId: number; photoAt: number }[] } | null = null;

  const ids = Object.keys(names).map(Number);
  const missing = () => ids.filter((id) => !photos.has(id) && !none.has(id));
  const entity = (id: number): LibraryEntity => ({
    entityId: id, kind: "actor", name: names[id]!, count: 1, avatarEntryId: null, photoAt: photos.get(id) ?? null, recentFolderIds: [],
  });
  const send = (event: LibraryActorPhotoProgress) => { for (const handler of handlers) handler(event); };
  const event = (state: LibraryActorPhotoState, javdbClosed = false): LibraryActorPhotoProgress => {
    const run = active!;
    return {
      sessionId: "s", jobId: run.jobId, done: run.done, total: run.total, found: run.found,
      later: run.total - run.found - run.none, remaining: run.total - run.found,
      javdbClosed, state, changed: run.pending.splice(0),
    };
  };

  const port = {
    entitiesPage: vi.fn(async (input: Parameters<LibraryPort["entitiesPage"]>[0]) => {
      const items = input.kind === "actor" ? ids.filter((id) => names[id]!.includes(input.query ?? "")).map(entity) : [];
      return {
        items: items.slice(0, input.limit ?? 200), nextCursor: null, total: items.length,
        missingPhotos: input.kind === "actor" && !input.query && !input.cursor ? missing().length : null,
      };
    }),
    actorPhotosStart: vi.fn(async () => {
      if (active) throw { code: "request_conflict" };
      active = { jobId: `job-${++jobs}`, total: missing().length, done: 0, found: 0, none: 0, pending: [] };
      return { jobId: active.jobId, total: active.total };
    }),
    actorPhotosCancel: vi.fn(async (_input: { expectedSessionId: string; jobId: string }) => undefined),
    actorPhotoUrls: vi.fn(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) =>
      entityIds.filter((id) => photos.has(id)).map((id) => ({ entityId: id, url: `photo:${id}:${photos.get(id)}` }))),
    onActorPhotosProgress: vi.fn(async (handler: (event: LibraryActorPhotoProgress) => void) => {
      handlers.add(handler);
      return () => { handlers.delete(handler); };
    }),
  };

  return {
    port,
    missing: () => missing().length,
    /** The photo is in the database; the event that names it may come later. */
    store(id: number) {
      photos.set(id, ++clock);
      active!.done += 1;
      active!.found += 1;
      active!.pending.push({ entityId: id, photoAt: clock });
    },
    /** All sources asked, no photo: the actor is not missing any more. */
    storeNone(id: number) { none.add(id); active!.done += 1; active!.none += 1; },
    /** Asked without an answer (network, closed door): no row, still missing. */
    pass() { active!.done += 1; },
    /** Photos that came by another way than this run. */
    fillElsewhere() { for (const id of missing()) photos.set(id, ++clock); },
    progress() { send(event("running")); },
    end(state: LibraryActorPhotoState, javdbClosed = false) {
      const last = event(state, javdbClosed);
      active = null;
      send(last);
    },
    /** An event as the host would send it, with single fields replaced. */
    forge(overrides: Partial<LibraryActorPhotoProgress>) {
      send({ sessionId: "s", jobId: "job-1", done: 0, total: 3, found: 0, later: 3, remaining: 3, javdbClosed: false, state: "running", changed: [], ...overrides });
    },
  };
}
