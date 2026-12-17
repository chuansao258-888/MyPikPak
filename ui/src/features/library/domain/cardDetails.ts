import type { ReactNode } from "react";
import type { LibraryWork } from "../../../domain/library";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { DriveEntry } from "../../../domain/drive";
import { zhCN } from "../../../locales/zh-CN";

export interface CardDetails {
  displayCode?: string | null;
  displayTitle?: string;
  displayMeta?: string;
  subtitleBadge?: ReactNode;
}

/** LIB-B04 poster copy: line 1 番号, line 2 title, meta actors or 「N 个视频」,
 *  works without a code show 「无番号」 hint plus counts. H0-W2: a work with
 *  subtitles carries the 字幕 badge only — the meta line no longer repeats
 *  「N 个字幕」, and every part is joined with the single 「·」 separator (H0-L35).
 *  H0-L29: one id→entry index instead of an `entries.find()` per work. */
export function buildCardDetails(
  works: LibraryWork[],
  entries: DriveEntry[],
  summaries: Record<string, WorkSummary>,
): Record<string, CardDetails> {
  const entriesById = new Map(entries.map((entry) => [entry.id, entry]));
  const details: Record<string, CardDetails> = {};
  for (const work of works) {
    const summary = summaries[work.folderId];
    const code = work.manualCode ?? work.code;
    const folderName = entriesById.get(work.folderId)?.name;
    const metaParts: string[] = [];
    if (!code) {
      metaParts.push(zhCN.library.cardNoCode);
    }
    if (summary?.videoCount) {
      metaParts.push(zhCN.library.cardVideos(summary.countsTruncated ? "200+" : summary.videoCount));
    }
    details[work.folderId] = {
      displayCode: code,
      displayTitle: work.title ?? folderName ?? work.folderId,
      displayMeta: metaParts.join(" · "),
    };
  }
  return details;
}
