import { useCallback, useEffect, useRef, useState } from "react";
import type { CloudTarget } from "../../../domain/cloud";
import { isMissingEntryError } from "../../../domain/portError";
import { zhCN } from "../../../locales/zh-CN";

const STORAGE_PREFIX = "mypikpak:cloud-target:";
const ROOT: CloudTarget = { id: null, name: zhCN.cloud.root };

export type CloudTargetListFolders = (input: {
  parentId: string | null;
  cursor?: string | null;
  expectedSessionId: string;
}) => Promise<unknown>;

export interface CloudTargetController {
  target: CloudTarget;
  setTarget: (target: CloudTarget) => void;
  /** LNK-4/F8: one background listing; only `drive_not_found` resets to root. */
  verifyTarget: (
    listFolders: CloudTargetListFolders | undefined,
    sessionId: string | null | undefined,
  ) => void;
}

function storageKey(accountKey: string): string {
  return `${STORAGE_PREFIX}${encodeURIComponent(accountKey)}`;
}

function parseTarget(raw: string | null): CloudTarget | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as unknown;
    if (typeof value !== "object" || value === null) return null;
    const { id, name } = value as { id?: unknown; name?: unknown };
    if ((id === null || typeof id === "string") && typeof name === "string" && name.length > 0) {
      return { id: id || null, name };
    }
  } catch {
    // malformed stored value: fall back to root
  }
  return null;
}

function readTarget(accountKey: string): CloudTarget {
  if (typeof window === "undefined") return ROOT;
  try {
    return parseTarget(window.localStorage.getItem(storageKey(accountKey))) ?? ROOT;
  } catch {
    return ROOT;
  }
}

/**
 * LNK-4: the last chosen cloud folder, remembered per account and shared by the
 * popup, the in-page card and the create form. The own window updates through
 * state; another window reaches it through the `storage` event.
 */
export function useCloudTarget(accountKey: string | null | undefined): CloudTargetController {
  const key = accountKey && accountKey.length > 0 ? accountKey : null;
  const [state, setState] = useState<{ key: string | null; target: CloudTarget }>(() => ({
    key,
    target: key ? readTarget(key) : ROOT,
  }));
  if (state.key !== key) {
    setState({ key, target: key ? readTarget(key) : ROOT });
  }
  const target = state.key === key ? state.target : (key ? readTarget(key) : ROOT);
  const keyRef = useRef(key);
  keyRef.current = key;
  const targetRef = useRef(target);
  targetRef.current = target;

  useEffect(() => {
    if (!key) return;
    const name = storageKey(key);
    const onStorage = (event: StorageEvent) => {
      if (event.key !== name) return;
      setState({ key, target: parseTarget(event.newValue) ?? ROOT });
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [key]);

  const setTarget = useCallback((next: CloudTarget) => {
    setState({ key: keyRef.current, target: next });
    const activeKey = keyRef.current;
    if (!activeKey) return;
    try {
      window.localStorage.setItem(
        storageKey(activeKey),
        JSON.stringify({ id: next.id, name: next.name }),
      );
    } catch {
      // storage unavailable: the in-memory choice still applies to this window
    }
  }, []);

  const clearTarget = useCallback((expectedKey: string, expectedId: string) => {
    if (keyRef.current !== expectedKey || targetRef.current.id !== expectedId) return;
    setState({ key: expectedKey, target: ROOT });
    try {
      window.localStorage.removeItem(storageKey(expectedKey));
    } catch {
      // best effort
    }
  }, []);

  const verifyTarget = useCallback(
    (listFolders: CloudTargetListFolders | undefined, sessionId: string | null | undefined) => {
      const activeKey = keyRef.current;
      const current = targetRef.current;
      if (!activeKey || !sessionId || !current.id || !listFolders) return;
      const folderId = current.id;
      void listFolders({ parentId: folderId, expectedSessionId: sessionId }).then(
        () => undefined,
        (error: unknown) => {
          if (isMissingEntryError(error)) clearTarget(activeKey, folderId);
        },
      );
    },
    [clearTarget],
  );

  return { target, setTarget, verifyTarget };
}
