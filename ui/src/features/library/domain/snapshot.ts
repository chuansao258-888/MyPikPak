import type { LibraryRoot, LibraryWork } from "../../../domain/library";

const key = (prefix: string, accountKey: string) => `mypikpak:library:${prefix}:${accountKey}`;

export function readSnapshot<T>(prefix: string, accountKey: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key(prefix, accountKey));
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

export function writeSnapshot(prefix: string, accountKey: string, value: unknown): void {
  try {
    localStorage.setItem(key(prefix, accountKey), JSON.stringify(value));
  } catch {
    /* best-effort local snapshot (STU-B01) */
  }
}

export const rootsSnapshot = {
  read: (accountKey: string) => readSnapshot<LibraryRoot[]>("roots", accountKey, []),
  write: (accountKey: string, roots: LibraryRoot[]) => writeSnapshot("roots", accountKey, roots),
};

export const worksSnapshot = {
  read: (accountKey: string) => readSnapshot<LibraryWork[]>("works", accountKey, []),
  write: (accountKey: string, works: LibraryWork[]) => writeSnapshot("works", accountKey, works),
};

export const PREFS_KEY_PREFIX = "mypikpak:library:prefs:";
