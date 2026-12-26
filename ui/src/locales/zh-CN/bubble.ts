import { formatCount } from "../../domain/format";

export const bubble = {
  ariaLabel: (active: number) => `云下载，${active} 个活动任务`,
  panelAria: "传输摘要",
  panelTitle: "传输",
  tabsAria: "传输摘要分类",
  tabs: { download: "下载", upload: "上传", cloud: "云端", scrape: "刮削", completed: "完成" },
  fullTransfers: "完整传输",
  collapse: "收起",
  cloudCreate: "+ 云下载",
  activeCount: (count: number) => `${count} 个进行中`,
  completedCount: (count: number) => `${count} 个已完成`,
  failedCount: (count: number) => `${count} 项失败`,
  failedSummary: (count: number) => `${count} 项任务失败`,
  goView: "去查看",
  unresolvedCount: (count: number) => `${count} 项待确认`,
  emptyDownload: "暂无本地下载任务",
  emptyCloud: "暂无云下载任务",
  emptyUpload: "暂无本地上传任务",
  emptyCompleted: "暂无已完成任务",
  emptyScrape: "暂无刮削任务",
  scrape: {
    reading: "正在读取",
    looking: (done: number, total: number) => `正在查找 ${formatCount(done)} / ${formatCount(total)}`,
    waiting: (total: number) => `查找完成 ${formatCount(total)} 部`,
    writing: (done: number, total: number) => `正在写入 ${formatCount(done)} / ${formatCount(total)}`,
    tally: (matched: number, unmatched: number) =>
      `已匹配 ${formatCount(matched)} 部 · 未匹配 ${formatCount(unmatched)} 部`,
    total: (total: number) => `共 ${formatCount(total)} 部`,
    actions: { stop: "停止", stop_writing: "停止写入", discard: "放弃结果" },
    states: {
      queued: "排队中",
      running: "查找中",
      matched: "已匹配",
      ambiguous: "待选择",
      not_found: "未匹配",
      failed: "查找失败",
      write_waiting: "等待写入",
      writing: "写入中",
      written: "已写入",
    },
  },
  // BUB-3-02: the source badge on a merged 完成 row.
  source: { cloud: "云端", upload: "上传", download: "下载" },
  // BUB-2b: selection affordances (still shared by list pages).
  rowAria: (name: string) => `选择任务 ${name}`,
  selectAll: "全选",
  clearSelection: "取消选择",
  selectedCount: (count: number) => `已选 ${count} 项`,
  // BUB-3: lightweight rows, footer and inline confirmation.
  removeItem: (name: string) => `移除任务 ${name}`,
  moreFolders: (count: number) => `还有 ${count} 个文件夹`,
  summaryCount: (count: number) => `共 ${count} 项任务`,
  clearAction: "清除…",
  deleteConfirmTitle: "删除任务？",
  clearConfirmTitle: (tab: string) => `清除${tab}任务？`,
  deleteConfirmHint: (count: number) => `将移除 ${count} 项任务记录。`,
  clearConfirmHint: "将清除该分类下的全部任务记录。",
  confirmBreakdown: (download: number, upload: number, cloud: number) => {
    const parts: string[] = [];
    if (download > 0) parts.push(`${download} 条下载`);
    if (upload > 0) parts.push(`${upload} 条上传`);
    if (cloud > 0) parts.push(`${cloud} 条云端`);
    return parts.length > 0 ? `含 ${parts.join("、")}任务。` : "";
  },
  deleteTasks: "删除任务",
  clearAll: "全部清除",
  deleteFilesTogether: "同时删除云盘文件",
  // BUB-3-03 / TRF-D04: download-only local cleanup, never for upload sources.
  deleteLocalFiles: (count: number) => `同时删除已下载到本地的文件（${count} 个）`,
  deleteLocalFilesHint: "仅删除由 MyPikPak 下载到本地的文件，不会删除云盘与上传源文件",
  deleteCloudFiles: "同时删除云盘文件",
  confirmDestructive: (mode: "delete" | "clear") => (mode === "delete" ? "删除并清理文件" : "清除并删除文件"),
  localFileNote: (count: number) => `其中 ${count} 项为本地任务，仅移除记录。`,
  confirm: "确定",
  cancel: "取消",
  busy: "处理中…",
  removeFailed: "移除任务失败，请重试。",
  clearFailed: "清除任务失败，请重试。",
  state: {
    queued: "排队中",
    running: "进行中",
    paused: "已暂停",
    completed: "已完成",
    failed: "失败",
    outcome_unknown: "待确认",
    removed: "已移除",
  },
} as const;
