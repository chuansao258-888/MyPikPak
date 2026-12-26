import { driveSpaceCode } from "../../../domain/driveSpace";
import type { LibraryWriteOp } from "../../../domain/library";
import { isOperationGoneError, isSessionChangedError, portErrorCode } from "../../../domain/portError";
import type { WriteGroup } from "./ledger";

/** SCT-4 d: what the core says after an error. */
export interface CoreAnswer {
  /** Works whose result the core still holds: they were not written. */
  held: ReadonlySet<string>;
  ops: LibraryWriteOp[];
  /** The unfinished write of each work; a loose video may stand in another folder by now. */
  open: ReadonlyMap<string, LibraryWriteOp>;
}

export interface WriteHost {
  /** False after a change of session: nothing more is sent. */
  alive: () => boolean;
  next: () => WriteGroup | null;
  commit: (group: WriteGroup) => Promise<unknown>;
  ask: (jobId: string) => Promise<CoreAnswer>;
  onWritten: (group: WriteGroup) => void;
  /** `refused` is the code when the core refused this one work before writing. */
  onSettled: (group: WriteGroup, answer: CoreAnswer, refused?: string | null) => void;
  /** The core did not say what became of the group. */
  onUnknown: (group: WriteGroup) => void;
  onJobGone: (group: WriteGroup, answer: CoreAnswer) => void;
  giveBack: (folderIds: string[]) => void;
  giveBackWaiting: () => void;
}

/** One group; false when nothing more may be sent. */
async function writeGroup(host: WriteHost, group: WriteGroup): Promise<boolean> {
  let error: unknown;
  try {
    await host.commit(group);
    if (host.alive()) host.onWritten(group);
    return host.alive();
  } catch (raw) {
    error = raw;
  }
  if (!host.alive() || isSessionChangedError(error)) return false;
  const answer = await host.ask(group.options.jobId).catch(() => null);
  if (!host.alive()) return false;
  if (!answer) {
    host.onUnknown(group);
    return false;
  }
  const code = portErrorCode(error);
  if (isOperationGoneError(error)) {
    host.onJobGone(group, answer);
    return false;
  }
  const noSpace = driveSpaceCode(code) !== null || group.folderIds.some((id) => driveSpaceCode(answer.open.get(id)?.error) !== null);
  const untouched = group.folderIds.every((id) => answer.held.has(id));
  if (untouched && !noSpace && group.folderIds.length > 1) {
    // SCT-4 c: one of them made the core refuse all; alone, only that one stays.
    for (const [index, id] of group.folderIds.entries()) {
      if (await writeGroup(host, { ...group, folderIds: [id] })) continue;
      if (host.alive()) host.giveBack(group.folderIds.slice(index + 1));
      return false;
    }
    return true;
  }
  host.onSettled(group, answer, untouched && !noSpace ? code : undefined);
  return !noSpace;
}

/** SCT-4: one group after the other until none waits, space is missing or the core no longer answers. */
export async function runWrites(host: WriteHost): Promise<void> {
  for (let group = host.next(); group; group = host.next()) {
    if (await writeGroup(host, group)) continue;
    if (host.alive()) host.giveBackWaiting();
    return;
  }
}
