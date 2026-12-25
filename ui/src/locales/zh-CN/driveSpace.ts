import { DRIVE_SPACE_CODES, type DriveSpaceCode } from "../../domain/driveSpace";

const [SPACE_FULL, TRAFFIC_QUOTA, DAILY_LIMIT] = DRIVE_SPACE_CODES;

/** SPC-B04/B05: the one wording of a full drive, shared by every place. */
export const driveSpace = {
  sentences: {
    [SPACE_FULL]: "云盘空间不足",
    [TRAFFIC_QUOTA]: "流量额度已用完",
    [DAILY_LIMIT]: "今天的任务数已用完，明天再试",
  } as Record<DriveSpaceCode, string>,
  viewSpace: "查看空间",
  /** SPC-B05: one line before the start; it never blocks. */
  shortfall: (free: string) => `云盘剩余 ${free}，可能放不下全部文件。`,
  /** SPC-B04: what was not done, appended to the refusal. */
  undone: {
    links: (done: number, remaining: number) => `已提交 ${done} 个，${remaining} 个未提交`,
    saved: (remaining: number) => `${remaining} 项未保存`,
    copied: (remaining: number) => `${remaining} 项未复制`,
    extract: "所选内容未解压",
    packed: "所选内容未打包",
    unpacked: "所选内容未解包",
    subtitle: "字幕未下载",
    works: (remaining: number) => `${remaining} 部作品未写入`,
    organized: (remaining: number) => `${remaining} 个番号未整理`,
  },
  /** The refusal sentence with what was not done in the same line. */
  message: (code: DriveSpaceCode, undone?: string) =>
    undone ? `${driveSpace.sentences[code]}，${undone}` : driveSpace.sentences[code],
};

/** Named views of the three sentences, so error tables need no code literal. */
export const driveSpaceSentences = {
  spaceFull: driveSpace.sentences[SPACE_FULL],
  trafficQuota: driveSpace.sentences[TRAFFIC_QUOTA],
  dailyLimit: driveSpace.sentences[DAILY_LIMIT],
};