import { describe, expect, it } from "vitest";
import {
  classifyLinksError,
  classifyLinksResult,
  classifyShareError,
  classifyShareGrantResult,
  classifySharePageResult,
  linksNoticeMessage,
  mergeShareSaveOutcomes,
  nextIdsForAttempt,
  saveAnnouncementCounts,
  savedShareText,
  shareNoticeMessage,
} from "../../src/app/hooks/runningSaveState";

describe("runningSaveState (LC-124 pure classifiers)", () => {
  it("classifies share grant results: saved, move_failed, partial, failed, unknown", () => {
    expect(classifyShareGrantResult({
      savedCount: 3, failedCount: 0, unknownCount: 0, targetPathLabel: "A",
      landedFolder: { id: "f1", name: "旅行" }, moveFailed: false,
    }).status).toBe("saved");

    expect(classifyShareGrantResult({
      savedCount: 3, failedCount: 0, unknownCount: 0, targetPathLabel: "A",
      landedFolder: { id: "p", name: "Pack From Shared" }, moveFailed: true,
    }).status).toBe("move_failed");

    expect(classifyShareGrantResult({
      savedCount: 2, failedCount: 1, unknownCount: 0, firstFailureCode: "drive_space_full",
      targetPathLabel: "A", landedFolder: { id: "p", name: "Pack From Shared" }, moveFailed: false,
    }).status).toBe("partial");

    expect(classifyShareGrantResult({
      savedCount: 0, failedCount: 1, unknownCount: 0, firstFailureCode: "drive_space_full",
      targetPathLabel: "A", landedFolder: null, moveFailed: false,
    }).status).toBe("failed");

    expect(classifyShareGrantResult({
      savedCount: 0, failedCount: 0, unknownCount: 1,
      targetPathLabel: "A", landedFolder: null, moveFailed: false,
    }).status).toBe("unknown");
  });

  it("classifies share errors: passcode, unavailable, reconcile/unknown, failed", () => {
    const passcode = classifyShareError({ code: "passcode_invalid", messageKey: "share.passcode_invalid", retry: "manual" });
    expect(passcode.status).toBe("passcode");
    expect(passcode.passcodeError).toBe("invalid");

    const gone = classifyShareError({ code: "share_expired", messageKey: "share.not_found", retry: "manual" });
    expect(gone.status).toBe("unavailable");
    expect(gone.unavailableReason).toBe("expired");

    const unknown = classifyShareError(
      { code: "outcome_unknown", messageKey: "share.mutation_unknown", retry: "reconcile", operationId: "op-1" },
      ["e1"],
      ["file1"],
      [],
    );
    expect(unknown.status).toBe("unknown");
    expect(unknown.receipt).toBe("op-1");

    const failed = classifyShareError({ code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" });
    expect(failed.status).toBe("failed");
    expect(failed.errorCode).toBe("drive_space_full");
  });

  it("classifies share page batch results and preserves previous entries", () => {
    const outcome = classifySharePageResult(
      {
        savedCount: 1,
        createdIds: ["c1"],
        targetPathLabel: "旅行",
        landedFolder: { id: "f1", name: "旅行" },
        moveFailed: false,
        results: [{ entryId: "e2", name: "b.mp4", outcome: "succeeded" }],
      },
      [
        { entryId: "e1", name: "a.mp4", outcome: "succeeded" },
        { entryId: "e2", name: "b.mp4", outcome: "failed", code: "network_failed" },
      ],
      ["e2"],
    );
    expect(outcome.status).toBe("saved");
    expect(outcome.savedCount).toBe(2);
    expect(outcome.failedCount).toBe(0);
  });

  it("classifies link results and errors", () => {
    expect(classifyLinksResult([]).status).toBe("failed");
    expect(classifyLinksResult([
      { index: 0, operationId: "o0", taskId: "t0", errorCode: null, outcome: "confirmed", fileName: null, fileSize: null, thumbnailPreviewUrl: null },
    ]).status).toBe("saved");
    expect(classifyLinksResult([
      { index: 0, operationId: "o0", taskId: "t0", errorCode: null, outcome: "confirmed", fileName: null, fileSize: null, thumbnailPreviewUrl: null },
      { index: 1, operationId: "o1", taskId: null, errorCode: "drive_space_full", outcome: "failed", fileName: null, fileSize: null, thumbnailPreviewUrl: null },
    ]).status).toBe("partial");
    expect(classifyLinksError(
      { code: "timeout", messageKey: "cloud.outcome_unknown", retry: "reconcile" },
      [{ index: 0, kind: "magnet", displayName: "m", operationId: "op-0" }],
    ).status).toBe("unknown");
  });

  it("R8: keeps ids on unknown outcome, mints new ones after confirmed failure", () => {
    let seq = 0;
    const mint = () => `req-${++seq}`;
    const prev = { requestId: "req-old", operationIds: { 0: "op-old-0" } };

    const kept = nextIdsForAttempt(prev, "unknown", mint, [0]);
    expect(kept.requestId).toBe("req-old");
    expect(kept.operationIds[0]).toBe("op-old-0");

    const fresh = nextIdsForAttempt(prev, "failed", mint, [0]);
    expect(fresh.requestId).toBe("req-1");
    expect(fresh.operationIds[0]).toBe("req-1-0");
  });

  it("keeps saved-share wording in one place and counts only in announcements", () => {
    expect(savedShareText("旅行")).toBe("已保存到「旅行」");
    expect(savedShareText("Pack From Shared", "旅行", true)).toBe("已保存到「Pack From Shared」，没能移到「旅行」");
    const outcome = classifyShareGrantResult({
      savedCount: 2, failedCount: 1, unknownCount: 0, firstFailureCode: "drive_space_full",
      targetPathLabel: "A", landedFolder: { id: "p", name: "Pack From Shared" }, moveFailed: false,
    });
    expect(shareNoticeMessage(outcome, "A")).toBe("已保存 2 项，1 项没有保存");
    expect(saveAnnouncementCounts(outcome)).toEqual({ done: 2, failed: 1 });
    expect(linksNoticeMessage(classifyLinksResult([
      { index: 0, operationId: "o0", taskId: "t0", errorCode: null, outcome: "confirmed", fileName: null, fileSize: null, thumbnailPreviewUrl: null },
    ]))).toBe("已加入云下载");
  });

  it("ST-1 creates failed item rows for every error when itemIds are provided and keeps previous rows", () => {
    const previous = [{ entryId: "prev-1", name: "prev.mp4", outcome: "succeeded" as const }];

    const net = classifyShareError(
      { code: "network_failed", messageKey: "network.failed", retry: "manual" },
      ["e1", "e2"],
      ["one.mp4", "two.mp4"],
      previous,
    );
    expect(net.status).toBe("failed");
    expect(net.results).toEqual([
      { entryId: "prev-1", name: "prev.mp4", outcome: "succeeded" },
      { entryId: "e1", name: "one.mp4", outcome: "failed", code: "network_failed" },
      { entryId: "e2", name: "two.mp4", outcome: "failed", code: "network_failed" },
    ]);
    expect(net.savedCount).toBe(1);
    expect(net.failedCount).toBe(2);

    const passcode = classifyShareError(
      { code: "passcode_invalid", messageKey: "share.passcode_invalid", retry: "manual" },
      ["e3"],
      ["three.mp4"],
      [],
    );
    expect(passcode.status).toBe("passcode");
    expect(passcode.results).toEqual([
      { entryId: "e3", name: "three.mp4", outcome: "failed", code: "passcode_invalid" },
    ]);

    const gone = classifyShareError(
      { code: "share_expired", messageKey: "share.not_found", retry: "manual" },
      ["e4"],
      ["four.mp4"],
      [],
    );
    expect(gone.status).toBe("unavailable");
    expect(gone.results).toEqual([
      { entryId: "e4", name: "four.mp4", outcome: "failed", code: "share_expired" },
    ]);

    // Clipboard share order (no itemIds) stays unchanged with no results.
    const clip = classifyShareError({ code: "network_failed", messageKey: "network.failed", retry: "manual" });
    expect(clip.results).toBeUndefined();
  });

  it("ST-1 keeps first order failure when merged with a second successful order", () => {
    const first = classifyShareError(
      { code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" },
      ["e1"],
      ["a.mp4"],
      [],
    );
    const second = classifySharePageResult(
      {
        savedCount: 1,
        createdIds: ["c2"],
        targetPathLabel: "旅行",
        landedFolder: { id: "f1", name: "旅行" },
        moveFailed: false,
        results: [{ entryId: "e2", name: "b.mp4", outcome: "succeeded" }],
      },
      [],
      ["e2"],
    );
    const merged = mergeShareSaveOutcomes(first, second);
    expect(merged.status).toBe("partial");
    expect(merged.savedCount).toBe(1);
    expect(merged.failedCount).toBe(1);
    expect(merged.results?.map((r) => [r.entryId, r.outcome])).toEqual([
      ["e1", "failed"],
      ["e2", "succeeded"],
    ]);
  });

  it("ST-3 formats move_failed message with folder name for one target and count for multiple", () => {
    expect(savedShareText("Pack From Shared", "旅行", true, 1)).toBe("已保存到「Pack From Shared」，没能移到「旅行」");
    expect(savedShareText("Pack From Shared", "旅行", true, 2)).toBe("已保存到「Pack From Shared」，没能移到 2 个目标文件夹");
  });
});
