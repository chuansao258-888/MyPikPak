import type { ReactNode } from "react";
import type { LibraryWork } from "../../../domain/library";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { DriveEntry } from "../../../domain/drive";

export interface CardDetails {
  displayCode?: string | null;
  displayTitle?: string;
  displayMeta?: string;
  subtitleBadge?: ReactNode;
}

/** LIB-B04 poster copy: line 1 番号, line 2 title, meta actors or 「N 个视频」,
 *  works without a code show 「无番号」 hint plus counts. */
export function buildCardDetails(
  works: LibraryWork[],
  entries: DriveEntry[],
  summaries: Record<string, WorkSummary>,
): Record<string, CardDetails> {
  const details: Record<string, CardDetails> = {};
  for (const work of works) {
    const summary = summaries[work.folderId];
    const code = work.manualCode ?? work.code;
    const folderName = entries.find((entry) => entry.id === work.folderId)?.name;
    const metaParts: string[] = [];
    if (!code) {
      metaParts.push("无番号");
    }
    if (summary?.videoCount) {
      const subtitles = summary.subtitleCount ? `，${summary.subtitleCount} 个字幕` : "";
      metaParts.push(`${summary.videoCount} 个视频${subtitles}`);
    }
    details[work.folderId] = {
      displayCode: code,
      displayTitle: work.title ?? folderName ?? work.folderId,
      displayMeta: metaParts.join(" · "),
    };
  }
  return details;
}
