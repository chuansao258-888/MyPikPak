import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { LibraryPort } from "../../../domain/library";
import type { ActorPhotoUrls } from "../domain/actorPhoto";

const MAX_IDS_PER_CALL = 100;
/** A failed address request is repeated once, this long after the failure. */
export const ACTOR_PHOTO_REPEAT_MS = 2000;

export interface ActorPhotoTarget {
  entityId: number;
  name: string;
  photoAt?: number | null;
}

interface Options {
  port: Pick<LibraryPort, "actorPhotoUrls">;
  sessionId: string;
  actors: readonly ActorPhotoTarget[];
  /** Names the page that shows the photos; another one is a new showing of every photo (V6). */
  shownIn?: string;
}

type Target = { entityId: number; photoAt: number; name: string };
/** V5: the id of a removed actor can be given to another one, so the name belongs to the key as well. */
const keyOf = (target: Target) => `${target.entityId}:${target.photoAt}:${target.name}`;

/** Asks the host for the addresses of the visible actor photos only; an actor
 *  that leaves the visible set drops its address so a later re-entry asks again
 *  (an evicted handle is re-issued when the row is shown again).
 *  U9: an address that does not come is null at once (cloud photo or letter) and is asked for once more.
 *  V6: so is an address whose picture fails, because the host has dropped it: once per showing. */
export function useActorPhotos({ port, sessionId, actors, shownIn = "" }: Options) {
  const [entries, setEntries] = useState<ReadonlyMap<string, string | null>>(() => new Map());
  const inFlight = useRef(new Set<string>());
  /** Photos whose address was dropped in this showing. */
  const dropped = useRef(new Set<string>());
  const generation = useRef(0);
  const repeats = useRef(new Set<ReturnType<typeof setTimeout>>());
  const targets = useMemo(() => {
    const byId = new Map<number, Target>();
    for (const actor of actors) {
      if (actor.photoAt == null) continue;
      byId.set(actor.entityId, { entityId: actor.entityId, photoAt: actor.photoAt, name: actor.name });
    }
    return [...byId.values()];
  }, [actors]);
  const wanted = useRef(new Set<string>());
  wanted.current = new Set(targets.map(keyOf));

  useEffect(() => {
    const timers = repeats.current;
    generation.current += 1;
    inFlight.current.clear();
    dropped.current.clear();
    setEntries(new Map());
    return () => {
      for (const timer of timers) clearTimeout(timer);
      timers.clear();
    };
  }, [sessionId]);

  const ask = useCallback((asked: readonly Target[], isRepeat: boolean) => {
    const token = generation.current;
    for (let index = 0; index < asked.length; index += MAX_IDS_PER_CALL) {
      const chunk = asked.slice(index, index + MAX_IDS_PER_CALL);
      for (const target of chunk) inFlight.current.add(keyOf(target));
      void port.actorPhotoUrls({ expectedSessionId: sessionId, entityIds: chunk.map((target) => target.entityId) }).catch(() => []).then((answers) => {
        if (token !== generation.current) return;
        for (const target of chunk) inFlight.current.delete(keyOf(target));
        const urls = new Map(answers.flatMap((answer) => answer.url ? [[answer.entityId, answer.url] as const] : []));
        setEntries((current) => new Map([...current, ...chunk.map((target) => [keyOf(target), urls.get(target.entityId) ?? null] as const)]));
        const lost = chunk.filter((target) => !urls.has(target.entityId));
        if (isRepeat || lost.length === 0) return;
        const timer = setTimeout(() => {
          repeats.current.delete(timer);
          ask(lost.filter((target) => wanted.current.has(keyOf(target))), true);
        }, ACTOR_PHOTO_REPEAT_MS);
        repeats.current.add(timer);
      });
    }
  }, [port, sessionId]);

  useEffect(() => {
    const lost = new Set(dropped.current);
    dropped.current.clear();
    if (lost.size) setEntries((current) => new Map([...current].filter(([key, url]) => url !== null || !lost.has(key))));
  }, [shownIn]);

  useEffect(() => {
    for (const key of dropped.current) if (!wanted.current.has(key)) dropped.current.delete(key);
    if ([...entries.keys()].some((key) => !wanted.current.has(key))) {
      setEntries((current) => new Map([...current].filter(([key]) => wanted.current.has(key))));
    }
    ask(targets.filter((target) => !entries.has(keyOf(target)) && !inFlight.current.has(keyOf(target))), false);
  }, [ask, entries, targets]);

  /** For the error of a picture; an address that is not (or no longer) in use here changes nothing. */
  const dropPhotoUrl = useCallback((failed: string) => {
    const key = [...entries].find(([, url]) => url === failed)?.[0];
    if (key === undefined) return;
    const isSecond = dropped.current.has(key);
    dropped.current.add(key);
    setEntries((current) => {
      const next = new Map(current);
      if (isSecond) next.set(key, null);
      else next.delete(key);
      return next;
    });
  }, [entries]);

  const photoUrls: ActorPhotoUrls = useMemo(() => new Map(targets.flatMap((target) => {
    const url = entries.get(keyOf(target));
    return url === undefined ? [] : [[target.entityId, url] as const];
  })), [entries, targets]);

  return { photoUrls, dropPhotoUrl };
}
