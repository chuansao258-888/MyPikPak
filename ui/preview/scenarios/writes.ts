import trashFixture from "../../../specs/fixtures/trash/items.tsv?raw";
import type { BatchItemResult, DriveEntry, DrivePort } from "../../src/features/files";
import type { ConfirmationScope, TrashEntry, TrashPort } from "../../src/features/trash";
import { directoryEntries, type driveFixtures } from "../fixtures/drive";

type DriveRow = (typeof driveFixtures)[number];

const trashFixtures = trashFixture.trimEnd().split(/\r?\n/).map((line) => {
  const [account, id, name, kind, category, size, deletedAt, parent, path] = line.split("\t");
  const entry: TrashEntry = {
    id: id!, name: name!, kind: kind as TrashEntry["kind"], category: category as TrashEntry["category"],
    sizeBytes: size ? Number(size) : null, deletedAt: deletedAt || null,
    originalParentId: parent === "__root__" ? null : parent!, originalPathLabel: path!, retentionLabel: null,
  };
  return { account: account!, entry };
});

function result(id: string, name: string, finalName: string | null = null): BatchItemResult {
  return { entryId: id, name, finalName, outcome: "succeeded" };
}

function numberedName(name: string, kind: DriveEntry["kind"], occupied: (name: string) => boolean) {
  const extension = kind === "file" ? Math.max(0, name.lastIndexOf(".")) : 0;
  const stem = extension ? name.slice(0, extension) : name;
  const suffix = extension ? name.slice(extension) : "";
  let candidate = name;
  for (let n = 1; occupied(candidate); n++) candidate = `${stem}(${n})${suffix}`;
  return candidate;
}

export function attachSyntheticWrites(
  drive: DrivePort,
  rows: DriveRow[],
  accountFor: (session: string) => string,
  changeScopeOnce: boolean,
  options: { delayMs?: number; fail?: "trash" | "rename" | "star" | "create"; shiftQuota?: (deltaBytes: number) => void } = {},
): TrashPort {
  let sequence = 0;
  const trash = trashFixtures.map((row) => ({ ...row }));
  // A missing parent exercises the same reselect flow as the desktop fake scenario.
  const missing = trash.find(({ entry }) => entry.id === "trash-video-1")!;
  missing.entry = { ...missing.entry, originalParentId: "preview-missing-parent" };
  const removed = new Map<string, DriveRow[]>();
  const epochs = new Map<string, number>();
  const tickets = new Map<string, { session: string; epoch: number; scope: ConfirmationScope }>();
  const epoch = (account: string) => epochs.get(account) ?? 0;
  const bump = (account: string) => epochs.set(account, epoch(account) + 1);
  const lookup = (account: string, id: string) => rows.find((row) => row.account === account && row.entry.id === id);
  const trashRows = (account: string) => trash.filter((row) => row.account === account);
  const folderLabel = (account: string, id: string | null) => id ? lookup(account, id)?.entry.name ?? "" : "全部文件";
  const nextName = (account: string, parent: string | null, entry: Pick<DriveEntry, "name" | "kind">, exclude?: string) =>
    numberedName(entry.name, entry.kind, (name) => rows.some((row) =>
      row.account === account && row.parent === parent && row.entry.name === name && row.entry.id !== exclude));
  const failed = (id: string, code: string): BatchItemResult => ({ entryId: id, name: id, outcome: "failed", code });
  const invalidated = { code: "confirmation_invalidated", messageKey: "trash.confirmation_invalidated", retry: "none" };
  const beforeWrite = async (kind: "trash" | "rename" | "star" | "create" | "restore" | "delete") => {
    if (options.delayMs && options.delayMs > 0) await new Promise<void>((resolve) => window.setTimeout(resolve, options.delayMs));
    if (options.fail === kind) throw { code: "write_failed", messageKey: "drive.not_found", retry: "manual" };
  };

  function subtree(account: string, root: string): DriveRow[] {
    return rows.filter((row) => row.account === account && row.parent === root)
      .flatMap((child) => [child, ...subtree(account, child.entry.id)]);
  }

  const transfer = (copy: boolean): NonNullable<DrivePort["copyEntries"]> => async (input) => {
    const account = accountFor(input.expectedSessionId);
    const target = input.targetFolderId;
    const results = input.entryIds.map((id) => {
      const row = lookup(account, id);
      if (!row || (target && lookup(account, target)?.entry.kind !== "folder")) return failed(id, "drive_not_found");
      const children = subtree(account, id);
      if (!copy && (target === id || children.some(({ entry }) => entry.id === target))) {
        return failed(id, "invalid_input");
      }
      const { name } = row.entry;
      const finalName = nextName(account, target, row.entry, copy ? undefined : id);
      if (copy) {
        const ids = new Map([row, ...children].map(({ entry }) => [entry.id, `preview-copy-${++sequence}`]));
        for (const node of [row, ...children]) {
          rows.push({
            account, parent: node === row ? target : ids.get(node.parent!)!,
            entry: { ...node.entry, id: ids.get(node.entry.id)!, name: node === row ? finalName : node.entry.name },
          });
        }
      } else {
        row.parent = target;
        row.entry = { ...row.entry, name: finalName };
      }
      return result(id, name, finalName);
    });
    return { results, targetLabel: folderLabel(account, target) };
  };

  drive.createFolder = async (input) => {
    await beforeWrite("create");
    const account = accountFor(input.expectedSessionId);
    const entry: DriveEntry = {
      id: `preview-new-${++sequence}`, name: input.name, kind: "folder", category: "folder",
      starred: false, modifiedAt: null, sizeBytes: null,
    };
    const suggestedName = nextName(account, input.parentId, entry);
    if (suggestedName !== entry.name) return { status: "name_conflict", suggestedName };
    rows.push({ account, parent: input.parentId, entry });
    return { status: "created", entry };
  };
  drive.renameEntry = async (input) => {
    await beforeWrite("rename");
    const account = accountFor(input.expectedSessionId);
    const row = lookup(account, input.entryId);
    if (!row) throw { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
    const entry = { ...row.entry, name: input.newName };
    const suggestedName = nextName(account, row.parent, entry, input.entryId);
    if (suggestedName !== entry.name) return { status: "name_conflict", suggestedName };
    row.entry = entry;
    return { status: "renamed", entry };
  };
  drive.setStarred = async (input) => {
    await beforeWrite("star");
    const account = accountFor(input.expectedSessionId);
    return input.entryIds.map((id) => {
      const row = lookup(account, id);
      if (!row) return failed(id, "drive_not_found");
      row.entry = { ...row.entry, starred: input.starred };
      return result(id, row.entry.name);
    });
  };
  drive.listFolders = async (input) => {
    const account = accountFor(input.expectedSessionId);
    const entries = directoryEntries(account, { ...input, filterCategory: "folder", sortField: "name", sortDirection: "asc" }, false, rows);
    if (!entries) throw { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
    const start = Number(input.cursor ?? 0);
    return { items: entries.slice(start, start + 4), nextCursor: start + 4 < entries.length ? String(start + 4) : null };
  };
  drive.moveEntries = transfer(false);
  drive.copyEntries = transfer(true);

  return {
    async list(input) {
      const account = accountFor(input.expectedSessionId);
      const all = trashRows(account);
      const entries = all.map(({ entry }) => entry).filter((entry) => {
        const filter = input.filterCategory ?? "all";
        return filter === "all" || entry.kind === filter || entry.category === filter;
      });
      if (input.sortDirection === "asc") entries.reverse();
      const start = Number(input.cursor ?? 0);
      return { items: entries.slice(start, start + 4), nextCursor: start + 4 < entries.length ? String(start + 4) : null, discoveredTotalCount: all.length, scopeEpoch: epoch(account) };
    },
    async moveToTrash(input) {
      await beforeWrite("trash");
      const account = accountFor(input.expectedSessionId);
      let movedBytes = 0;
      const results = input.entryIds.map((id) => {
        const row = lookup(account, id);
        if (!row) return failed(id, "drive_not_found");
        const { name, kind, category, sizeBytes } = row.entry;
        movedBytes += sizeBytes ?? 0;
        const group = [row, ...subtree(account, id)];
        removed.set(`${account}:${id}`, group);
        trash.unshift({ account, entry: {
          id, name, kind, category, sizeBytes, deletedAt: "2026-11-23T12:00:00+08:00",
          originalParentId: row.parent, originalPathLabel: folderLabel(account, row.parent), retentionLabel: null,
        } });
        for (const node of group) rows.splice(rows.indexOf(node), 1);
        return result(id, name);
      });
      if (results.some(({ outcome }) => outcome === "succeeded")) {
        bump(account);
        options.shiftQuota?.(-movedBytes);
      }
      return results;
    },
    async restore(input) {
      await beforeWrite("restore");
      const account = accountFor(input.expectedSessionId);
      const entries = trashRows(account).filter(({ entry }) => input.entryIds.includes(entry.id));
      const missing = entries.filter(({ entry }) => input.targetFolderId == null && entry.originalParentId && !lookup(account, entry.originalParentId));
      if (missing.length) return {
        status: "original_parent_missing", missingEntryIds: missing.map(({ entry }) => entry.id),
        originalPathLabel: missing[0]!.entry.originalPathLabel,
      };
      let restoredBytes = 0;
      const results = input.entryIds.map((id) => {
        const row = entries.find(({ entry }) => entry.id === id);
        if (!row) return failed(id, "trash_not_found");
        const { name, kind, category, sizeBytes, originalParentId } = row.entry;
        restoredBytes += sizeBytes ?? 0;
        const parent = input.targetFolderId ?? originalParentId;
        const finalName = nextName(account, parent, row.entry);
        const group = removed.get(`${account}:${id}`);
        rows.push({
          account, parent, entry: { ...(group?.[0]?.entry ?? { id, kind, category, sizeBytes, starred: false, modifiedAt: null }), name: finalName },
        }, ...(group?.slice(1) ?? []));
        removed.delete(`${account}:${id}`);
        trash.splice(trash.indexOf(row), 1);
        return result(id, name, finalName);
      });
      if (entries.length) bump(account);
      if (restoredBytes > 0) options.shiftQuota?.(restoredBytes);
      return { status: "restored", results, targetLabel: folderLabel(account, input.targetFolderId ?? null) };
    },
    async issueConfirmation(input) {
      const account = accountFor(input.expectedSessionId);
      const scope: ConfirmationScope = input.scope.kind === "empty_all"
        ? { kind: "empty_all", discoveredTotalCount: trashRows(account).length, scopeEpoch: epoch(account) }
        : { kind: "delete_selected", targetIds: [...new Set(input.scope.targetIds)].sort() };
      const confirmationToken = `preview-confirm-${++sequence}`;
      tickets.set(confirmationToken, { session: input.expectedSessionId, epoch: epoch(account), scope });
      return { confirmationToken, scope };
    },
    async deletePermanently(input) {
      await beforeWrite("delete");
      const account = accountFor(input.expectedSessionId);
      const ticket = tickets.get(input.confirmationToken);
      tickets.delete(input.confirmationToken);
      if (ticket?.session !== input.expectedSessionId || ticket.epoch !== epoch(account) || ticket.scope.kind !== "delete_selected") throw invalidated;
      let deletedBytes = 0;
      const results = ticket.scope.targetIds.map((id) => {
        const row = trashRows(account).find(({ entry }) => entry.id === id);
        if (!row) return failed(id, "trash_not_found");
        deletedBytes += row.entry.sizeBytes ?? 0;
        trash.splice(trash.indexOf(row), 1);
        removed.delete(`${account}:${id}`);
        return result(id, row.entry.name);
      });
      if (results.some(({ outcome }) => outcome === "succeeded")) {
        bump(account);
        options.shiftQuota?.(-deletedBytes);
      }
      return { results, newScopeEpoch: epoch(account), remainingTotalCount: trashRows(account).length };
    },
    async empty(input) {
      const account = accountFor(input.expectedSessionId);
      const ticket = tickets.get(input.confirmationToken);
      tickets.delete(input.confirmationToken);
      if (changeScopeOnce) {
        changeScopeOnce = false;
        const row = trashRows(account)[0];
        if (row) trash.push({ account, entry: { ...row.entry, id: "preview-scope-new", name: "新增回收站项" } });
        bump(account);
      }
      const all = trashRows(account);
      if (ticket?.session !== input.expectedSessionId || ticket.epoch !== epoch(account)
        || ticket.scope.kind !== "empty_all" || ticket.scope.discoveredTotalCount !== all.length) throw invalidated;
      let emptiedBytes = 0;
      for (const row of all) {
        emptiedBytes += row.entry.sizeBytes ?? 0;
        trash.splice(trash.indexOf(row), 1);
        removed.delete(`${account}:${row.entry.id}`);
      }
      bump(account);
      if (all.length > 0) options.shiftQuota?.(-emptiedBytes);
      return { deletedTotalCount: all.length, newScopeEpoch: epoch(account) };
    },
  };
}
