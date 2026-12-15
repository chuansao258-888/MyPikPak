import { useState } from "react";
import { newRequestId } from "../../../domain/id";
import type { DuplicateGroup, DuplicateVerification, DuplicatesPort } from "../../../domain/duplicates";

const chunks = <T,>(items: readonly T[], size: number) => Array.from({ length: Math.ceil(items.length / size) }, (_, i) => items.slice(i * size, (i + 1) * size));

export interface DuplicateCleanupProgress {
  phase: "verifying" | "trashing" | "restoring";
  done: number;
  total: number;
}

/** CTL-7: files the provider could not confirm. They are never trashed. */
export interface DuplicateSkippedFile {
  id: string;
  name: string;
}

export function useDuplicateCleanup(port: DuplicatesPort, sessionId: string, onFinished: () => void) {
  const [pending, setPending] = useState(false);
  const [confirmation, setConfirmation] = useState(false);
  const [progress, setProgress] = useState<DuplicateCleanupProgress | null>(null);
  const [notice, setNotice] = useState<{
    succeeded: string[];
    failed: number;
    unknown: number;
    skipped: DuplicateSkippedFile[];
    retryIds: string[];
  } | null>(null);
  const cleanup = async (groups: readonly DuplicateGroup[], keepIds: ReadonlySet<string>, markedIds: readonly string[]) => {
    if (!markedIds.length || pending) return;
    setPending(true);
    setConfirmation(false);
    const markedNames = groups
      .flatMap((group) => group.entries)
      .filter((entry) => markedIds.includes(entry.id))
      .map((entry) => ({ id: entry.id, name: entry.name }));
    const pairs = groups.flatMap((group) => {
      const keep = group.entries.find((entry) => keepIds.has(entry.id));
      return keep ? group.entries.filter((entry) => markedIds.includes(entry.id)).map((entry) => ({ group, keep, entry })) : [];
    });
    try {
      const verifications = new Map<string, DuplicateVerification>();
      const ids = [...new Set(pairs.flatMap(({ keep, entry }) => [keep.id, entry.id]))];
      setProgress({ phase: "verifying", done: 0, total: ids.length });
      let verifiedCount = 0;
      for (const batch of chunks(ids, 8)) {
        const result = await port.verify({ expectedSessionId: sessionId, entryIds: batch });
        result.forEach((item) => verifications.set(item.entryId, item));
        verifiedCount += batch.length;
        setProgress({ phase: "verifying", done: verifiedCount, total: ids.length });
      }
      const valid = pairs.filter(({ group, keep, entry }) => {
        const keeper = verifications.get(keep.id);
        const duplicate = verifications.get(entry.id);
        return keeper?.exists && !keeper.trashed && !keeper.unverified && keeper.contentHash === group.contentHash && keeper.sizeBytes === group.sizeBytes
          && duplicate?.exists && !duplicate.trashed && !duplicate.unverified && duplicate.contentHash === group.contentHash && duplicate.sizeBytes === group.sizeBytes;
      });
      const skipped = pairs.filter((pair) => !valid.includes(pair))
        .map(({ entry }) => ({ id: entry.id, name: entry.name }));
      const retryIds = pairs.filter((pair) => !valid.includes(pair)).map(({ entry }) => entry.id);
      if (valid.length) {
        const memberships = await port.entryMemberships({ expectedSessionId: sessionId, entryIds: valid.map(({ entry }) => entry.id) });
        const membershipByEntry = new Map(memberships.map((item) => [item.entryId, item.collectionIds]));
        const validCollections = new Set(await port.listCollectionIds({ expectedSessionId: sessionId }));
        const additions = new Map<string, Set<string>>();
        for (const { keep, entry } of valid) {
          const target = additions.get(keep.id) ?? new Set<string>();
          membershipByEntry.get(entry.id)?.forEach((id) => { if (validCollections.has(id)) target.add(id); });
          additions.set(keep.id, target);
        }
        for (const [entryId, collectionIds] of additions) {
          if (collectionIds.size) await port.setMemberships({ expectedSessionId: sessionId, entryIds: [entryId], addCollectionIds: [...collectionIds], removeCollectionIds: [] });
        }
      }
      const succeeded: string[] = [];
      let failed = pairs.length - valid.length;
      let unknown = 0;
      let trashedCount = 0;
      if (valid.length) setProgress({ phase: "trashing", done: 0, total: valid.length });
      for (const batch of chunks(valid.map(({ entry }) => entry.id), 128)) {
        const results = await port.moveToTrash({ expectedSessionId: sessionId, entryIds: batch, requestId: newRequestId() });
        for (const result of results) {
          if (result.outcome === "succeeded") succeeded.push(result.entryId);
          else if (result.outcome === "failed") { failed++; retryIds.push(result.entryId); }
          else if (result.operationId) {
            const reconciled = await port.reconcileMutation({ expectedSessionId: sessionId, mutationReceiptId: result.operationId });
            if (typeof reconciled === "object" && reconciled !== null && "results" in reconciled) {
              const resolved = (reconciled as { results: { entryId: string; outcome: string }[] }).results.find((item) => item.entryId === result.entryId);
              if (resolved?.outcome === "succeeded") succeeded.push(result.entryId);
              else if (resolved?.outcome === "failed") failed++;
              else unknown++;
            } else unknown++;
          } else unknown++;
        }
        trashedCount += batch.length;
        setProgress({ phase: "trashing", done: trashedCount, total: valid.length });
      }
      const previousSucceeded = notice?.succeeded ?? [];
      setNotice({ succeeded: [...new Set([...previousSucceeded, ...succeeded])], failed, unknown, skipped, retryIds: [...new Set(retryIds)] });
      if (succeeded.length) onFinished();
    } catch {
      setNotice({ succeeded: notice?.succeeded ?? [], failed: markedIds.length, unknown: 0, skipped: markedNames, retryIds: [...markedIds] });
    } finally {
      setProgress(null);
      setPending(false);
    }
  };
  const undo = async () => {
    if (!notice?.succeeded.length || pending) return;
    setPending(true);
    setProgress({ phase: "restoring", done: 0, total: notice.succeeded.length });
    try {
      const restored = new Set<string>();
      let processed = 0;
      for (const batch of chunks(notice.succeeded, 128)) {
        const result = await port.restore({ expectedSessionId: sessionId, entryIds: batch, requestId: newRequestId() });
        if (result.status !== "restored") continue;
        for (const item of result.results) {
          if (item.outcome === "succeeded") restored.add(item.entryId);
          else if (item.outcome === "failed") continue;
          else if (item.operationId) {
            const reconciled = await port.reconcileMutation({ expectedSessionId: sessionId, mutationReceiptId: item.operationId });
            if (typeof reconciled === "object" && reconciled !== null && "results" in reconciled) {
              const resolved = (reconciled as { results: { entryId: string; outcome: string }[] }).results.find((candidate) => candidate.entryId === item.entryId);
              if (resolved?.outcome === "succeeded") restored.add(item.entryId);
            }
          }
        }
        processed += batch.length;
        setProgress({ phase: "restoring", done: processed, total: notice.succeeded.length });
      }
      const remaining = notice.succeeded.filter((id) => !restored.has(id));
      if (remaining.length) setNotice({ ...notice, succeeded: remaining });
      else setNotice(null);
      if (restored.size) onFinished();
    } finally {
      setProgress(null);
      setPending(false);
    }
  };
  return { pending, progress, confirmation, setConfirmation, notice, cleanup, undo };
}
