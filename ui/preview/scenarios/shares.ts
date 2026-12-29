import type { BatchItemResult, ReconcileResult } from "../../src/features/files";
import type { ShareExpiration, SharePort, ShareRecord, SharedFile } from "../../src/features/shares/types";
import { type FirstCallSwitch, wrapFirstCall } from "./switches";

const presetLabel = { seven: "7天后过期", fourteen: "14天后过期", thirty: "30天后过期" } as const;
function expirationLabel(expiration: ShareExpiration): string {
  if (expiration.kind === "forever") return "永久有效";
  if (expiration.kind === "preset") return presetLabel[expiration.days];
  return `${expiration.date.year}年${expiration.date.month}月${expiration.date.day}日`;
}

const externalItems: SharedFile[] = [
  { id: "shared:preview:item-2", name: "旅行照片", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: "2026-11-21T10:00:00+08:00", starred: false },
  { id: "shared:preview:item-3", name: "灯塔远眺.mp4", kind: "file", category: "video", sizeBytes: 245_366_784, modifiedAt: "2026-11-22T10:00:00+08:00", starred: false },
  { id: "shared:preview:item-4", name: "海湾清晨.jpg", kind: "file", category: "image", sizeBytes: 7_864_320, modifiedAt: "2026-11-22T09:00:00+08:00", starred: false },
  { id: "shared:preview:item-1", name: "行程计划.pdf", kind: "file", category: "doc", sizeBytes: 1024, modifiedAt: "2026-11-21T08:00:00+08:00", starred: false },
];

const externalChildren: Record<string, SharedFile[]> = {
  "shared:preview:item-2": [
    { id: "shared:preview:item-2-sub", name: "海边", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: "2026-11-21T11:00:00+08:00", starred: false },
    { id: "shared:preview:item-2-pic", name: "礁石长曝光.jpg", kind: "file", category: "image", sizeBytes: 14_155_776, modifiedAt: "2026-11-20T18:00:00+08:00", starred: false },
  ],
  "shared:preview:item-2-sub": [
    { id: "shared:preview:item-2-sub-pic", name: "黄昏全景.jpg", kind: "file", category: "image", sizeBytes: 19_293_798, modifiedAt: "2026-11-20T19:00:00+08:00", starred: false },
  ],
};

function findExternalItem(id: string): SharedFile | undefined {
  return externalItems.find((item) => item.id === id)
    ?? Object.values(externalChildren).flat().find((item) => item.id === id);
}

export function createSyntheticShare(
  mode: string,
  snapshotOptions: { netSnapshots?: boolean; netSnapshotFail?: boolean; netSnapshotDelayMs?: number } = {},
  listSwitch?: FirstCallSwitch,
) {
  const parityRows: { status: ShareRecord["status"]; expirationDisplayLabel: string | null; statusLabel?: string | null }[] = [
    { status: "active", expirationDisplayLabel: "永久有效" },
    { status: "active", expirationDisplayLabel: "4天后过期" },
    { status: "deleted", expirationDisplayLabel: null, statusLabel: "文件已被删除" },
    { status: "expired", expirationDisplayLabel: "7 天", statusLabel: "分享已过期" },
    { status: "sensitiveResource", expirationDisplayLabel: null },
    { status: "auditing", expirationDisplayLabel: null },
    { status: "prohibited", expirationDisplayLabel: null },
  ];
  const sample = (id: number): ShareRecord => {
    const names = ["海边日记.mp4", "拍摄清单.pdf", "配乐参考.zip", "旅行照片", "夏季归档", "演示视频.mkv", "文档合集"];
    const name = names[id - 1]!;
    const parity = mode === "parity" ? parityRows[id - 1] : undefined;
    return {
      id: `share-${id}`, name,
      status: parity?.status ?? (id === 3 ? "revoked" : id % 3 === 1 ? "active" : "expired"),
      expirationDisplayLabel: parity
        ? parity.expirationDisplayLabel
        : id === 4 ? "4天后过期" : id % 3 === 1 ? "永久有效" : "7 天",
      statusLabel: parity?.statusLabel ?? null,
      createdAt: "2026-11-22T10:00:00+08:00", modifiedAt: id === 1 ? "2026-11-22T10:00:00+08:00" : null,
      sizeBytes: id === 1 ? 632291328 : null, viewCount: id === 1 ? 15 : null, saveCount: id === 1 ? 2 : null,
      followerCount: id === 1 ? 5 : null, fileCount: id === 1 ? 1 : null,
      entryKind: name.includes(".") ? "file" : "folder",
    };
  };
  const records = Array.from({ length: mode === "parity" ? parityRows.length : 5 }, (_, index) => sample(index + 1));
  const secrets = new Map<string, string>();
  const revoked = new Set<string>();
  let nextId = records.length;
  let ticket: { token: string; session: string; ids: string[] } | null = null;
  let tokenSequence = 0;
  let saveAttempts = 0;
  let appendAttempts = 0;
  let revokeAttempts = 0;
  const calls: { create: string[]; copy: number; save: { requestId: string; itemIds: string[] }[]; reconcile: number; list: number; resolve: number } =
    { create: [], copy: 0, save: [], reconcile: 0, list: 0, resolve: 0 };
  let reconciliation: ReconcileResult = { status: "unresolved", results: [] };
  const failUnknown = () => ({ code: "outcome_unknown", messageKey: "share.mutation_unknown", retry: "reconcile", operationId: "share-preview:1" });
  const invalidConfirmation = () => ({ code: "confirmation_invalidated", messageKey: "share.confirmation_invalidated", retry: "none" });
  const detail = (record: ShareRecord) => ({ record, shareUrl: `https://mypikpak.com/s/DEMO-${record.id}`, passcode: secrets.get(record.id) ?? null });
  const requiredRecord = (id: string) => {
    const record = records.find((record) => record.id === id);
    if (!record) throw { code: "share_not_found", retry: "none", messageKey: "share.not_found" };
    return record;
  };
  const port: SharePort = {
    async create(input) {
      calls.create.push(input.requestId);
      const record = {
        ...sample(1), id: `share-${++nextId}`, name: "新建分享", status: "active" as const,
        expirationDisplayLabel: expirationLabel(input.expiration),
      };
      if (input.requirePassword) secrets.set(record.id, "2468");
      records.unshift(record);
      if (mode === "create-unknown") {
        reconciliation = { status: "resolved", results: [{ entryId: record.id, name: record.name, outcome: "succeeded" }] };
        throw failUnknown();
      }
      // LC-8: the real create answer carries no size.
      const answer = mode === "create-no-size" ? { ...record, sizeBytes: null } : record;
      return { ...detail(answer), clipboardCopied: mode !== "clipboard-failure" };
    },
    async copyLink() { calls.copy += 1; return { copied: true }; },
    async list({ statusFilter, cursor }) {
      calls.list += 1;
      if (cursor && mode === "append-error" && appendAttempts++ === 0) {
        throw { code: "network_failed", messageKey: "share.append_failed", retry: "manual" };
      }
      if (cursor && mode === "cursor-invalid" && appendAttempts++ === 0) {
        throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      }
      const visible = records.filter((record) => !revoked.has(record.id));
      const items = statusFilter === "all" ? visible : visible.filter((record) => record.status === statusFilter);
      const start = cursor === "second" ? 2 : 0;
      return { items: items.slice(start, cursor ? items.length : 2),
        nextCursor: mode === "cursor-repeat" && cursor ? cursor : items.length > 2 && !cursor ? "second" : null,
        counts: mode === "counts-missing" ? null : {
          all: visible.length,
          active: visible.filter((record) => record.status === "active").length,
          expired: visible.filter((record) => record.status === "expired").length,
        } };
    },
    async get({ shareId }) { return detail(requiredRecord(shareId)); },
    async update({ shareId, expiration }) {
      const record = requiredRecord(shareId);
      record.expirationDisplayLabel = expirationLabel(expiration);
      return { record: { ...record } };
    },
    async issueConfirmation({ shareIds, expectedSessionId }) {
      const ids = [...new Set(shareIds)].sort();
      ticket = { token: `confirmation-${++tokenSequence}`, session: expectedSessionId, ids };
      return { confirmationToken: ticket.token, shareIds: ticket.ids };
    },
    async revoke({ confirmationToken, expectedSessionId }) {
      if (!ticket || ticket.token !== confirmationToken || ticket.session !== expectedSessionId) throw invalidConfirmation();
      const ids = ticket.ids;
      ticket = null;
      if (mode === "reconfirm" && revokeAttempts++ === 0) throw invalidConfirmation();
      return { results: ids.map((id) => {
        revoked.add(id);
        return { entryId: id, name: requiredRecord(id).name, outcome: "succeeded" };
      }) };
    },
    async reconcile() { calls.reconcile += 1; return reconciliation; },
    async resolve({ passcode }) {
      calls.resolve += 1;
      if (mode === "expired" || mode === "revoked" || mode === "not_found") return { status: "unavailable", reason: mode };
      if (mode === "passcode") {
        if (!passcode) return { status: "passcode_required" };
        if (passcode !== "2468") throw { code: "passcode_invalid", messageKey: "share.passcode_invalid", retry: "manual" };
      }
      if (mode === "space-full") {
        const pdf = externalItems.find((item) => item.name.endsWith(".pdf"))!;
        const folder = externalItems.find((item) => item.kind === "folder")!;
        return {
          status: "ok",
          snapshot: { handle: "preview", titleLabel: "夏日旅行", items: [{ ...pdf, sizeBytes: 70 * 1024 ** 3 }, folder] },
        };
      }
      const items = mode === "single-own" ? externalItems.filter((item) => item.name.endsWith(".pdf")) : externalItems;
      return { status: "ok", snapshot: { handle: "preview", titleLabel: "夏日旅行", items } };
    },
    async browse({ parentId }) {
      const items = !parentId ? externalItems : (externalChildren[parentId] ?? []);
      return { items, nextCursor: null };
    },
    async save({ itemIds, targetFolderId, requestId }) {
      calls.save.push({ requestId, itemIds });
      if (mode === "single-own") throw { code: "share_restore_own", messageKey: "share.restore_own", retry: "none" };
      if (mode === "space-full") {
        return {
          results: itemIds.map((id) => ({
            entryId: id, name: findExternalItem(id)?.name ?? id,
            outcome: "failed" as const, code: "drive_space_full",
          })),
          savedCount: 0,
          targetPathLabel: "全部文件", createdIds: [], landedFolder: null, moveFailed: false,
        };
      }
      saveAttempts++;
      const firstAttemptSucceeds = mode === "move-failed" || mode === "normal-save";
      const results: BatchItemResult[] = itemIds.map((id, index) => ({
        entryId: id, name: findExternalItem(id)?.name ?? id,
        outcome: !firstAttemptSucceeds && saveAttempts === 1 && index === 1 ? "failed" : "succeeded",
      }));
      if (mode === "save-timeout" && saveAttempts === 1) {
        reconciliation = { status: "resolved", results };
        throw failUnknown();
      }
      return { results, savedCount: results.filter((item) => item.outcome === "succeeded").length,
        targetPathLabel: targetFolderId ? "旅行照片" : "全部文件",
        createdIds: results.filter((item) => item.outcome === "succeeded").map((item) => `new-${item.entryId}`),
        landedFolder: mode === "move-failed" ? { id: "landing", name: "Pack From Shared" } : { id: targetFolderId, name: targetFolderId ? "旅行照片" : "全部文件" },
        moveFailed: mode === "move-failed" };
    },
  };
  if (snapshotOptions.netSnapshots) {
    const baseList = port.list!;
    port.loadSnapshot = async () => {
      await new Promise<void>((resolve) => window.setTimeout(resolve, 10));
      return {
        items: [{ ...sample(1), id: "snapshot-share", name: "快照分享.mp4" }],
        nextCursor: null,
        counts: { all: 1, active: 1, expired: 0 },
      };
    };
    port.list = async (input) => {
      if (snapshotOptions.netSnapshotDelayMs) {
        await new Promise<void>((resolve) => window.setTimeout(resolve, snapshotOptions.netSnapshotDelayMs));
      }
      if (snapshotOptions.netSnapshotFail) {
        throw { code: "network_failed", messageKey: "errors.network_failed", retry: "manual" };
      }
      return baseList(input);
    };
  }
  wrapFirstCall(port, "list", listSwitch);
  return { port, calls };
}
