import type { TarPackResult } from "../../src/domain/cloud";
import type { DriveEntry } from "../../src/features/files";

interface DriveRecord { account: string | undefined; parent: string | null; entry: DriveEntry }

export type SyntheticTarRun = Pick<TarPackResult, "convertedIds" | "stoppedId" | "errorCode">;
export type SyntheticTar = (action: "pack" | "unpack", account: string, entryIds: readonly string[]) => SyntheticTarRun;

/** `files/pack` and `files/unpack`: in place, in order, and the first refusal ends the run (DRV-11). */
export function createSyntheticTar(
  records: readonly DriveRecord[],
  onConverted: (account: string, parents: (string | null)[]) => void,
): SyntheticTar {
  // LC-56: the server unpacks only what it packed itself.
  const packed = new Set<string>();
  const convert = (action: "pack" | "unpack", row: DriveRecord): string | null => {
    const { entry } = row;
    if (action === "pack") {
      if (!records.some((child) => child.account === row.account && child.parent === entry.id)) return "tar_folder_empty";
      packed.add(entry.id);
      Object.assign(entry, { name: `${entry.name}.tar`, kind: "file", category: "archive", sizeBytes: 64 * 1024 * 1024 });
      return null;
    }
    if (!packed.delete(entry.id)) return "tar_unpack_refused";
    Object.assign(entry, { name: entry.name.replace(/\.tar$/, ""), kind: "folder", category: "folder", sizeBytes: null });
    return null;
  };
  return (action, account, entryIds) => {
    const run: SyntheticTarRun = { convertedIds: [], stoppedId: null, errorCode: null };
    const parents = new Set<string | null>();
    for (const id of entryIds) {
      const row = records.find((item) => item.account === account && item.entry.id === id);
      run.errorCode = row ? convert(action, row) : `tar_${action}_failed`;
      if (!row || run.errorCode) {
        run.stoppedId = id;
        break;
      }
      run.convertedIds.push(id);
      parents.add(row.parent);
    }
    if (parents.size) onConverted(account, [...parents]);
    return run;
  };
}
