import { useEffect, useState, type Dispatch, type SetStateAction } from "react";
import type { LibraryPort, LibraryRoot, LibraryWork } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

interface Options {
  libraryPort: LibraryPort;
  sessionId: string;
  importFolders: (folderIds: string[]) => Promise<void>;
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
  roots: LibraryRoot[];
  setRoots: Dispatch<SetStateAction<LibraryRoot[]>>;
  reloadRoots: () => Promise<void>;
  works: LibraryWork[];
  setWorks: Dispatch<SetStateAction<LibraryWork[]>>;
  reloadWorks: () => Promise<void>;
  removeWorkCounts: (works: LibraryWork[]) => () => void;
  refreshCounts: () => void;
  reloadEntities: () => Promise<unknown>[];
  reloadFacets: () => void;
  setPageError: (message: string) => void;
}

// reuse-ignore: hook that calls LibraryPort; the match is its own parameter type
export function useLibraryRootActions({
  libraryPort,
  sessionId,
  importFolders,
  resolveFolder,
  roots,
  setRoots,
  reloadRoots,
  works,
  setWorks,
  reloadWorks,
  removeWorkCounts,
  refreshCounts,
  reloadEntities,
  reloadFacets,
  setPageError,
}: Options) {
  const [dialogOpen, setDialogOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [rootLocations, setRootLocations] = useState<Record<string, { name: string; path: string }>>({});

  useEffect(() => {
    let active = true;
    if (!resolveFolder) {
      return;
    }
    void Promise.all(
      roots.map(async (root) => [root.rootId, await resolveFolder(root.rootId)] as const),
    )
      .then((locations) => {
        if (active) {
          setRootLocations(Object.fromEntries(locations));
        }
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [resolveFolder, roots]);

  const importRoots = async (ids: string[]) => {
    setPageError("");
    setDialogOpen(false);
    await importFolders(ids);
  };

  const removeRoot = async (root: LibraryRoot) => {
    const oldRoots = roots;
    const oldWorks = works;
    setRoots(roots.filter((item) => item.rootId !== root.rootId));
    const removed = oldWorks.filter((work) => work.rootId === root.rootId);
    setWorks(oldWorks.filter((work) => work.rootId !== root.rootId));
    const restoreCounts = removeWorkCounts(removed);
    setManageOpen(false);
    try {
      await libraryPort.rootRemove({ expectedSessionId: sessionId, rootId: root.rootId });
      await reloadRoots();
      await reloadWorks();
      refreshCounts();
      await Promise.all(reloadEntities());
      reloadFacets();
    } catch {
      setRoots(oldRoots);
      setWorks(oldWorks);
      restoreCounts();
      setPageError(zhCN.library.removeFailed);
    }
  };

  return {
    dialogOpen,
    setDialogOpen,
    manageOpen,
    setManageOpen,
    rootLocations,
    importRoots,
    removeRoot,
  };
}
