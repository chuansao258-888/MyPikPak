import type { DriveEntry, DriveListOutput } from "../src/features/files";

export interface FixturePageSpec {
  cursor: string | undefined;
  output: DriveListOutput;
}

export const ROOT_PAGE_1: DriveEntry[] = [
  {
    id: "fixture-video-1",
    name: "海边日记.mp4",
    kind: "file",
    category: "video",
    sizeBytes: 632_291_328,
    modifiedAt: "2026-11-22T18:12:00+08:00",
  },
  {
    id: "fixture-folder-travel",
    name: "旅行照片",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-22T17:30:00+08:00",
  },
  {
    id: "fixture-doc-1",
    name: "拍摄清单.pdf",
    kind: "file",
    category: "doc",
    sizeBytes: 8_493_465,
    modifiedAt: "2026-11-21T14:20:00+08:00",
  },
  {
    id: "fixture-archive-1",
    name: "配乐参考.zip",
    kind: "file",
    category: "archive",
    sizeBytes: 44_669_337,
    modifiedAt: "2026-11-21T09:10:00+08:00",
  },
  {
    id: "fixture-folder-deep",
    name: "2026 夏季归档",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-20T16:00:00+08:00",
  },
  {
    id: "fixture-folder-empty",
    name: "空归档夹",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-19T12:00:00+08:00",
  },
  {
    id: "fixture-folder-error",
    name: "异常测试目录",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-18T11:00:00+08:00",
  },
  {
    id: "fixture-folder-dup",
    name: "重复游标测试",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-17T10:00:00+08:00",
  },
];

export const ROOT_PAGE_2: DriveEntry[] = [
  {
    id: "fixture-image-1",
    name: "海岸日出.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 12_897_484,
    modifiedAt: "2026-11-20T06:45:00+08:00",
  },
  {
    id: "fixture-other-null",
    name: "未同步元信息.bin",
    kind: "file",
    category: "other",
    sizeBytes: null,
    modifiedAt: null,
  },
  {
    id: "fixture-doc-2",
    name: "行程说明.docx",
    kind: "file",
    category: "doc",
    sizeBytes: 2_411_724,
    modifiedAt: "2026-11-19T20:15:00+08:00",
  },
  {
    id: "fixture-audio-1",
    name: "海浪环境声.mp3",
    kind: "file",
    category: "audio",
    sizeBytes: 18_874_368,
    modifiedAt: "2026-11-18T22:00:00+08:00",
  },
  {
    id: "fixture-image-2",
    name: "海风剪影.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 9_646_899,
    modifiedAt: "2026-11-18T19:00:00+08:00",
  },
  {
    id: "fixture-doc-long",
    name: "器材清单一览表_用于窄窗长中文截断与可读性检查.xlsx",
    kind: "file",
    category: "doc",
    sizeBytes: 1_572_864,
    modifiedAt: "2026-11-17T15:30:00+08:00",
  },
  {
    id: "fixture-archive-2",
    name: "剪辑工程模板.zip",
    kind: "file",
    category: "archive",
    sizeBytes: 156_237_824,
    modifiedAt: "2026-11-16T11:20:00+08:00",
  },
  {
    id: "fixture-video-2",
    name: "海港夜色延时摄影原始母版文件.mp4",
    kind: "file",
    category: "video",
    sizeBytes: 1_932_735_283,
    modifiedAt: "2026-11-15T21:40:00+08:00",
  },
];

export const TRAVEL_PAGE_1: DriveEntry[] = [
  {
    id: "travel-img-1",
    name: "海湾清晨.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 7_864_320,
    modifiedAt: "2026-11-22T07:10:00+08:00",
  },
  {
    id: "travel-video-1",
    name: "灯塔远眺.mp4",
    kind: "file",
    category: "video",
    sizeBytes: 245_366_784,
    modifiedAt: "2026-11-22T08:40:00+08:00",
  },
  {
    id: "travel-doc-1",
    name: "拍摄笔记.md",
    kind: "file",
    category: "doc",
    sizeBytes: 14_336,
    modifiedAt: "2026-11-21T20:05:00+08:00",
  },
  {
    id: "travel-folder-sub",
    name: "海岸与灯塔",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-21T16:15:00+08:00",
  },
];

export const TRAVEL_PAGE_2: DriveEntry[] = [
  {
    id: "travel-img-2",
    name: "礁石长曝光.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 14_155_776,
    modifiedAt: "2026-11-20T18:55:00+08:00",
  },
  {
    id: "travel-img-3",
    name: "黄昏全景.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 19_293_798,
    modifiedAt: "2026-11-20T17:48:00+08:00",
  },
];

export const SYNTHETIC_DIRECTORY_PAGES: Record<string, Record<string, DriveListOutput>> = {
  __root__: {
    __first__: { items: ROOT_PAGE_1, nextCursor: "root-p2" },
    "root-p2": { items: ROOT_PAGE_2, nextCursor: null },
  },
  "fixture-folder-travel": {
    __first__: { items: TRAVEL_PAGE_1, nextCursor: "travel-p2" },
    "travel-p2": { items: TRAVEL_PAGE_2, nextCursor: null },
  },
  "travel-folder-sub": {
    __first__: {
      items: [
        {
          id: "sub-img-1",
          name: "灯塔晨光.jpg",
          kind: "file",
          category: "image",
          sizeBytes: 6_291_456,
          modifiedAt: "2026-11-21T06:20:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "fixture-folder-deep": {
    __first__: {
      items: [
        {
          id: "deep-level-2",
          name: "海岸与灯塔",
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: "2026-11-20T15:50:00+08:00",
        },
        {
          id: "deep-doc-1",
          name: "归档索引.txt",
          kind: "file",
          category: "doc",
          sizeBytes: 4_096,
          modifiedAt: "2026-11-20T15:40:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "deep-level-2": {
    __first__: {
      items: [
        {
          id: "deep-level-3",
          name: "精选原片",
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: "2026-11-20T15:30:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "deep-level-3": {
    __first__: {
      items: [
        {
          id: "deep-level-4",
          name: "待修图",
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: "2026-11-20T15:20:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "deep-level-4": {
    __first__: {
      items: [
        {
          id: "deep-level-5",
          name: "导出样张",
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: "2026-11-20T15:10:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "deep-level-5": {
    __first__: {
      items: [
        {
          id: "deep-final-video",
          name: "最终成片_4K.mp4",
          kind: "file",
          category: "video",
          sizeBytes: 858_993_459,
          modifiedAt: "2026-11-20T15:00:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "fixture-folder-empty": {
    __first__: { items: [], nextCursor: null },
  },
  "fixture-folder-error": {
    __first__: {
      items: [
        {
          id: "recovered-item-1",
          name: "重试后恢复的目录项.pdf",
          kind: "file",
          category: "doc",
          sizeBytes: 3_145_728,
          modifiedAt: "2026-11-18T11:30:00+08:00",
        },
      ],
      nextCursor: null,
    },
  },
  "fixture-folder-dup": {
    __first__: {
      items: [
        {
          id: "dup-item-1",
          name: "分页样本_第1页.mp4",
          kind: "file",
          category: "video",
          sizeBytes: 120_586_240,
          modifiedAt: "2026-11-17T10:05:00+08:00",
        },
      ],
      nextCursor: "dup-cursor",
    },
    "dup-cursor": {
      items: [
        {
          id: "dup-item-2",
          name: "分页样本_第2页.jpg",
          kind: "file",
          category: "image",
          sizeBytes: 5_242_880,
          modifiedAt: "2026-11-17T10:10:00+08:00",
        },
      ],
      // Intentionally repeats cursor to verify stopped_duplicate_cursor guard
      nextCursor: "dup-cursor",
    },
  },
};
