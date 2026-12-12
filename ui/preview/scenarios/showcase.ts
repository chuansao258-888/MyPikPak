import type { CollectionsPort } from "../../src/domain/collections";
import type { DriveCategory } from "../../src/features/files";
import type { HistoryEntry } from "../../src/features/history";
import type { TransferTask } from "../../src/features/transfers";
import type { driveFixtures } from "../fixtures/drive";

export const showcaseAccount = {
  scope: "showcase",
  label: "林晓",
  usedBytes: Math.round(1.24 * 1024 ** 4),
  totalBytes: 6 * 1024 ** 4,
};
export const showcaseClock = () => new Date("2026-12-12T20:00:00+08:00");

const documentaries = [
  ["c01", "峡湾之境", 6], ["c02", "苏格兰高地", 4], ["c03", "雪线以上", 5],
  ["c04", "苔原与瀑布", 3], ["c05", "花岗岩山谷", 4], ["c06", "海蚀柱", 2],
  ["c07", "海岸线", 3], ["c08", "城市黎明", 1], ["c09", "草原之王", 6],
  ["c10", "四季果园", 2], ["c11", "冰原海象", 3], ["c12", "湖上独舟", 1],
  ["c15", "深海水母", 4], ["c16", "彩虹瀑布", 2],
] as const;
const documentRoot = "showcase-documentaries";
const travelRoot = "showcase-travel";
const workRoot = "showcase-work";
const videoId = (cover: string, number: number) => `${cover}-video-${number}`;
const photoId = (number: number) => `showcase-photo-${number}`;
const digits = (number: number) => String(number).padStart(2, "0");
const mib = (value: number) => Math.round(value * 1024 ** 2);
const gib = (value: number) => Math.round(value * 1024 ** 3);

export function createShowcase() {
  const records: typeof driveFixtures = [];
  const thumbnails = new Map<string, string>();
  const add = (
    id: string, parent: string | null, name: string, category: DriveCategory,
    sizeBytes: number | null, modifiedAt: string, image?: string,
  ) => {
    records.push({
      account: showcaseAccount.scope,
      parent,
      entry: { id, name, category, kind: category === "folder" ? "folder" : "file", sizeBytes, modifiedAt, starred: false },
    });
    if (image) thumbnails.set(id, `/__showcase/${image}.jpg`);
  };

  add(documentRoot, null, "纪录片", "folder", null, "2026-12-12T16:40:00+08:00");
  add(travelRoot, null, "旅行照片 2026", "folder", null, "2026-12-11T19:20:00+08:00");
  add(workRoot, null, "工作资料", "folder", null, "2026-12-10T16:35:00+08:00");
  add("showcase-music", null, "音乐", "folder", null, "2026-12-08T11:28:00+08:00");
  add("showcase-books", null, "电子书", "folder", null, "2026-12-05T21:15:00+08:00");
  add("showcase-downloads", null, "下载", "folder", null, "2026-12-03T19:10:00+08:00");
  add("showcase-family", null, "年度家庭视频.mp4", "video", gib(2.64), "2026-12-09T20:15:00+08:00", "s04");
  add("showcase-passport", null, "护照扫描.pdf", "doc", mib(2.6), "2026-12-01T11:42:00+08:00");
  add("showcase-contract", null, "装修合同.docx", "doc", mib(1.2), "2026-11-27T14:50:00+08:00");
  add("showcase-graduation", null, "毕业典礼.mp4", "video", gib(3.78), "2026-11-22T18:10:00+08:00", "s03");

  for (const [index, [cover, title, count]] of documentaries.entries()) {
    const folder = `showcase-${cover}`;
    const added = index < 7 ? `12-${digits(12 - index)}` : `11-${digits(30 - index + 7)}`;
    add(folder, documentRoot, title, "folder", null, `2026-${added}T16:30:00+08:00`);
    add(`${folder}-cover`, folder, "封面.jpg", "image", mib(0.48 + index * 0.025), `2026-${added}T16:25:00+08:00`, cover);
    for (let episode = 1; episode <= count; episode++) {
      const still = `s${digits((index + episode - 1) % 6 + 1)}`;
      add(videoId(cover, episode), folder, `第 ${episode} 集.mp4`, "video",
        gib(1.2 + ((index * 7 + episode * 11) % 37) / 10), `2026-${added}T15:${digits(50 - episode * 4)}:00+08:00`, still);
      if (episode === 1 || (index === 0 && episode <= 3)) {
        add(`${folder}-subtitle-${episode}`, folder, `第 ${episode} 集.srt`, "other",
          28_000 + index * 1_427 + episode * 2_319, `2026-${added}T15:${digits(49 - episode * 4)}:00+08:00`);
      }
    }
    if (index === 0) {
      add(`${folder}-still-1`, folder, "峡湾晨雾.jpg", "image", mib(0.72), "2026-12-12T16:12:00+08:00", "s01");
      add(`${folder}-still-2`, folder, "沿岸暮色.jpg", "image", mib(0.84), "2026-12-12T16:10:00+08:00", "s02");
    }
  }

  for (let number = 1; number <= 28; number++) {
    add(photoId(number), travelRoot, `IMG_${2040 + number}.jpg`, "image",
      mib(3 + (number * 17 % 61) / 10), `2026-11-${digits(29 - Math.floor((number - 1) / 7))}T17:${digits(55 - number)}:00+08:00`,
      `p${digits(number)}`);
  }
  add("showcase-travel-video-1", travelRoot, "VID_2050.mp4", "video", mib(226), "2026-11-28T17:45:30+08:00", "s05");
  add("showcase-travel-video-2", travelRoot, "VID_2063.mp4", "video", mib(143), "2026-11-26T17:32:30+08:00", "s06");
  add("showcase-slides", workRoot, "季度汇报.pptx", "doc", mib(28.4), "2026-12-10T16:34:00+08:00");
  add("showcase-budget", workRoot, "预算 2027.xlsx", "doc", mib(0.64), "2026-12-09T10:25:00+08:00");
  add("showcase-roadmap", workRoot, "产品路线图.pdf", "doc", mib(3.7), "2026-12-06T14:05:00+08:00");

  return { records, thumbnailUrl: (id: string) => thumbnails.get(id) };
}

export async function seedShowcaseCollections(port: CollectionsPort, expectedSessionId: string) {
  const create = async (name: string, entryIds: string[], parentId: string | null = null) => {
    const { collectionId } = await port.create({ expectedSessionId, name, parentId });
    if (entryIds.length) {
      await port.setMemberships({ expectedSessionId, entryIds, addCollectionIds: [collectionId], removeCollectionIds: [] });
    }
    return collectionId;
  };
  await create("纪录片", documentaries.map(([cover]) => `showcase-${cover}`));
  await create("旅行", [travelRoot, photoId(2), photoId(9), photoId(17)]);
  await create("稍后观看", [videoId("c01", 3), videoId("c03", 1), videoId("c15", 2)]);
  const work = await create("工作", []);
  await create("2027 规划", ["showcase-budget", "showcase-roadmap"], work);
}

function titleForEntry(records: typeof driveFixtures, entryId: string) {
  const row = records.find(({ entry }) => entry.id === entryId)!;
  const work = records.find(({ parent, entry }) => parent === documentRoot && entry.id === row.parent);
  return work ? `${work.entry.name} ${row.entry.name}` : row.entry.name;
}

export function showcaseHistory({ records, thumbnailUrl }: ReturnType<typeof createShowcase>): HistoryEntry[] {
  const watches = [
    [videoId("c01", 1), "12T18:42", 2_184_000, 3_520_000],
    ["showcase-travel-video-1", "12T13:18", 53_000, 144_000],
    [videoId("c01", 2), "11T22:05", 468_000, 3_120_000],
    [videoId("c02", 2), "11T19:20", 1_236_000, 3_396_000],
    [videoId("c04", 1), "09T21:35", 1_680_000, 2_580_000],
    ["showcase-travel-video-2", "08T20:16", 92_000, 112_000],
    [videoId("c09", 3), "06T15:40", 1_554_000, 3_600_000],
  ] as const;
  return watches.map(([entryId, watchedAt, positionMs, durationMs]) => ({
    entryId, eventId: `${entryId}-play`, name: titleForEntry(records, entryId), category: "video",
    status: "resumable", updatedAt: `2026-12-${watchedAt}:00+08:00`,
    positionMs, durationMs, thumbnailUrl: thumbnailUrl(entryId)!,
  }));
}

export function showcaseTransfers(records: typeof driveFixtures): TransferTask[] {
  const downloads = [
    [videoId("c01", 3), "running", 0.46, null],
    [videoId("c02", 1), "queued", 0, null],
    ["showcase-travel-video-1", "completed", 1, "2026-12-12T10:21:00+08:00"],
    ["showcase-slides", "completed", 1, "2026-12-11T16:34:00+08:00"],
    [photoId(9), "completed", 1, "2026-12-09T20:12:00+08:00"],
  ] as const;
  return downloads.map(([sourceEntryId, state, fraction, completedAt], index) => {
    const { entry } = records.find(({ entry }) => entry.id === sourceEntryId)!;
    return {
      transferId: `preview-transfer-${index + 1}`, sourceEntryId, name: titleForEntry(records, sourceEntryId),
      category: entry.category, totalBytes: entry.sizeBytes, transferredBytes: Math.round(entry.sizeBytes! * fraction),
      state, destinationLabel: "下载", completedAt, canDeleteLocalFile: state === "completed",
      speedBytesPerSec: state === "running" ? mib(8.4) : null,
    };
  });
}
