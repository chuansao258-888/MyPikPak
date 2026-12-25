import type { LibraryActorPhotoChange } from "../../../domain/library";

export interface ActorPhotoEntity {
  entityId: number;
  avatarEntryId?: string | null;
  photoAt?: number | null;
}

/** entityId → address of the local photo; null when the host did not give one (U9). */
export type ActorPhotoUrls = ReadonlyMap<number, string | null>;

export type ActorPhotoSource =
  | { kind: "photo"; url: string }
  | { kind: "cloud"; url: string }
  | { kind: "letter" };

/** The cloud photo is asked for only when there is no local photo, or no address of it. */
export function wantsCloudPhoto(entity: ActorPhotoEntity, photoUrls: ActorPhotoUrls): boolean {
  return entity.photoAt == null || photoUrls.get(entity.entityId) === null;
}

/** APH-R1: local photo → cloud photo (avatar_entry_id) → first letter. */
export function actorPhotoSource(
  entity: ActorPhotoEntity,
  photoUrls: ActorPhotoUrls,
  thumbnailUrls: ReadonlyMap<string, string>,
): ActorPhotoSource {
  if (!wantsCloudPhoto(entity, photoUrls)) {
    // The letter stands while the address is on its way, so that no other photo flashes up.
    const url = photoUrls.get(entity.entityId);
    return url ? { kind: "photo", url } : { kind: "letter" };
  }
  if (entity.avatarEntryId) {
    const url = thumbnailUrls.get(entity.avatarEntryId);
    if (url) return { kind: "cloud", url };
  }
  return { kind: "letter" };
}

/** The photos the host has named in this session, by actor: entityId → photoAt. */
export type SessionPhotos = ReadonlyMap<number, number>;

export function addSessionPhotos(known: SessionPhotos, changes: readonly LibraryActorPhotoChange[]): SessionPhotos {
  const fresh = changes.filter((change) => (known.get(change.entityId) ?? 0) < change.photoAt);
  return fresh.length ? new Map([...known, ...fresh.map((change) => [change.entityId, change.photoAt] as const)]) : known;
}

/** The newer photo wins, whether the row or the session has it; unchanged rows and lists keep their identity. */
export function withSessionPhotos<T extends { entityId: number; photoAt?: number | null }>(items: T[], photos: SessionPhotos): T[] {
  let altered = false;
  const next = items.map((item) => {
    const photoAt = photos.get(item.entityId);
    if (photoAt === undefined || photoAt <= (item.photoAt ?? 0)) return item;
    altered = true;
    return { ...item, photoAt };
  });
  return altered ? next : items;
}
