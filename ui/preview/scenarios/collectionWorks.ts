import type { CollectionsPort } from "../../src/domain/collections";
import type { CollectionWorksPort, WorkCover, WorkSummary } from "../../src/domain/collectionWorks";
import type { DriveEntry } from "../../src/domain/drive";
import type { HistoryEntry } from "../../src/features/history";
import type { driveFixtures } from "../fixtures/drive";
import { makeSyntheticSvgUrl } from "./viewer";

/** COL-3g preview fixture: the cover image "original" is 1600 CSS px wide. */
export const COL3G_FIXTURE_ORIGINAL_WIDTH = 1600;

type Row = (typeof driveFixtures)[number];
const modifiedAt = "2026-12-01T00:00:00Z";

export function seedCinemaRecords(account: string, records: Row[], large: boolean) {
  const insert = (id: string, name: string, category: DriveEntry["category"], parent: string | null = null) => {
    const kind = category === "folder" ? "folder" : "file";
    records.push({ account, parent, entry: { id, name, category, kind, sizeBytes: kind === "file" ? 256 * 1024 * 1024 : null, modifiedAt, starred: false } });
    return id;
  };
  const works = Array.from({ length: large ? 1100 : 18 }, (_, index) => {
    const number = index + 1;
    const id = insert(`col3-work-${number}`, `电影作品 ${String(number).padStart(2, "0")}`, "folder");
    for (let clip = 1; clip <= (number === 2 ? 3 : 1); clip++) insert(`${id}-video-${clip}`, `第 ${clip} 集.mp4`, "video", id);
    if (number !== 1) insert(`${id}-cover`, "电影海报.jpg", "image", id);
    if (number === 2) {
      insert(`${id}-subtitle-1`, "第 1 集.srt", "other", id);
      insert(`${id}-subtitle-2`, "第 2 集.srt", "other", id);
      insert(`${id}-still-1`, "剧照 01.jpg", "image", id);
      insert(`${id}-still-2`, "剧照 02.jpg", "image", id);
      insert(`${id}-other`, "幕后花絮.pdf", "doc", id);
      insert(`${id}-nested`, "花絮", "folder", id);
    }
    const extra = number === 3 ? 99 : number === 4 ? 598 : 0;
    for (let i = 0; i < extra; i++) insert(`${id}-extra-${i}`, `附录 ${i}.txt`, "doc", id);
    return id;
  });
  const plain = insert("col3-plain", "普通资料夹", "folder");
  const nested = insert("col3-nested", "嵌套资料夹", "folder", plain);
  insert("col3-doc", "笔记.txt", "doc", nested);
  const loose = insert("col3-loose", "独立短片.mp4", "video");
  return { works, plain, nested, loose };
}

export function createSyntheticCollectionWorks(
  records: Row[],
  accountFor: (session: string) => string,
  collections: CollectionsPort,
  driveTest?: { coverImageCalls?: { entryId: string; modifiedAt?: string | null }[] },
  media?: { thumbnailUrl: (entryId: string) => string | undefined; history?: HistoryEntry[] },
): CollectionWorksPort {
  const manual = new Map<string, string>();
  const workHistory = new Map(media?.history?.map(({ entryId, positionMs, durationMs, status, updatedAt }) =>
    [entryId, { positionMs, durationMs, status, updatedAtMs: Date.parse(updatedAt) }]));
  const children = (account: string, id: string) => records.filter((row) => row.account === account && row.parent === id).map((row) => row.entry);
  const inspect = (account: string, folderId: string) => {
    const rows = children(account, folderId);
    const images = rows.filter((entry) => entry.category === "image");
    const rawVideos = rows.filter((entry) => entry.category === "video");
    const manualId = manual.get(`${account}:${folderId}`);
    const manualCover = images.find((image) => image.id === manualId);
    const entry = manualCover ?? images[0] ?? rawVideos[0];
    const cover: WorkCover | null = entry ? { entryId: entry.id, modifiedAt: entry.modifiedAt, source: manualCover ? "manual" : entry.category === "image" ? "auto" : "videoFrame" } : null;
    const videos = rawVideos.map((video, index) => ({
      entry: video,
      subtitleEntryIds: rows.filter((row) => {
        const stem = video.name.replace(/\.[^.]+$/, "");
        return row.name.startsWith(`${stem}.`) && /\.(?:srt|ass|ssa|vtt)$/i.test(row.name);
      }).map((row) => row.id),
      history: folderId === "col3-work-2"
        ? index === 0
          ? { positionMs: 4_170_000, durationMs: 6_700_000, status: "resumable", updatedAtMs: Date.parse(modifiedAt) }
          : index === 1
            ? { positionMs: 1_200_000, durationMs: 1_200_000, status: "resumable", updatedAtMs: Date.parse(modifiedAt) - 60_000 }
            : null
        : workHistory.get(video.id) ?? null,
    }));
    const first = videos[0];
    const summary: WorkSummary = {
      folderId, coverage: "complete", isWork: videos.length > 0, videoCount: videos.length,
      imageCount: images.length, subtitleCount: videos.reduce((count, video) => count + video.subtitleEntryIds.length, 0),
      countsTruncated: rows.filter((row) => row.kind === "file").length > 200, cover,
      firstVideoId: first?.entry.id ?? null,
      resume: first?.history ? { entryId: first.entry.id, positionMs: first.history.positionMs, durationMs: first.history.durationMs, updatedAtMs: first.history.updatedAtMs } : null,
    };
    return { rows, images, videos, summary };
  };
  return {
    async workSummaries({ expectedSessionId, folderIds }) {
      const account = accountFor(expectedSessionId);
      return folderIds.map((id) => inspect(account, id).summary);
    },
    async workDetail({ expectedSessionId, folderId }) {
      const { rows, images, videos, summary } = inspect(accountFor(expectedSessionId), folderId);
      const [membership] = await collections.entryMemberships({ expectedSessionId, entryIds: [folderId] });
      return {
        folderId, coverage: "complete", cover: summary.cover,
        totalSizeBytes: rows.reduce((total, row) => total + (row.sizeBytes ?? 0), 0),
        videos, stills: images, subfolders: rows.filter((row) => row.kind === "folder"),
        // UI-83: like the core, without NFO files.
        others: rows.filter((row) => row.kind === "file" && !["video", "image"].includes(row.category) && !row.name.toLowerCase().endsWith(".nfo")),
        alsoIn: membership?.collectionIds ?? [],
      };
    },
    async setWorkCover({ expectedSessionId, folderId, imageEntryId }) {
      const account = accountFor(expectedSessionId);
      const key = `${account}:${folderId}`;
      if (imageEntryId) {
        if (!inspect(account, folderId).images.some((image) => image.id === imageEntryId)) throw new Error("collections.invalid_input");
        manual.set(key, imageEntryId);
      } else {
        manual.delete(key);
      }
      return { cover: inspect(account, folderId).summary.cover };
    },
    async workCoverImage({ expectedSessionId, entryId, modifiedAt }) {
      driveTest?.coverImageCalls?.push({ entryId, modifiedAt });
      const entry = records.find((row) => row.account === accountFor(expectedSessionId) && row.entry.id === entryId)?.entry;
      if (!entry || entry.category !== "image") throw new Error("viewer.unsupported");
      const url = media?.thumbnailUrl(entryId);
      if (url) return { url };
      const hue = [...entryId].reduce((sum, ch) => (sum * 31 + ch.charCodeAt(0)) % 360, 7);
      return { url: makeSyntheticSvgUrl("", COL3G_FIXTURE_ORIGINAL_WIDTH, 1000, hue) };
    },
  };
}
