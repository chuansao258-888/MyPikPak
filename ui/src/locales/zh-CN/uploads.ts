import { DRIVE_SPACE_MESSAGE_KEYS } from "../../domain/driveSpace";

const FILE_FAILURE_REASONS: Record<string, string> = {
  source_unreadable: "无法读取",
  source_changed: "本地文件已变更",
  network_failed: "网络中断",
  rate_limited: "服务器限流",
  storage_failed: "本机数据库写入失败",
  file_failed: "文件上传失败",
  missing_after_retry: "校验时未在云端找到",
  outcome_unknown: "上传结果未确认",
  checkpoint_rejected: "分片校验失效",
  drive_timeout: "云端响应超时",
  upload_limit_exceeded: "超出上传限制",
  drive_invalid_response: "云端返回数据异常",
  drive_pagination_limit: "云端目录分页超限",
  permission_denied: "无权执行此操作",
  invalid_input: "上传参数无效",
  unsupported_capability: "当前不支持此上传能力",
  ipc_failed: "上传请求未完成",
};

const JOB_STOP_REASONS: Record<string, string> = {
  ...FILE_FAILURE_REASONS,
  space: "云盘空间不足",
  traffic: "本月上传流量已用完",
  daily: "今日上传任务数已达上限",
  target_deleted: "目标文件夹已被删除",
  target_parent_deleted: "目标文件夹和它的上级都已被删除",
  folder_too_large: "文件夹超出本次上传上限",
  cancelled: "已取消",
  cancelled_worker: "上传任务意外中止",
};

export const uploads = {
  toolbar: "上传",
  title: "本地上传",
  queueTitle: "传输 · 本地上传",
  queuePath: "任务队列 / 本地上传",
  downloadTab: "PC 下载",
  // The port reports a lost queue with one key for both tabs (transfer.sync_failed).
  syncFailed: "上传进度同步失败，请重试。",
  pick: { files: "上传文件", folder: "上传文件夹" },
  pickHint: { files: "选择本地文件上传", folder: "保留目录结构上传" },
  add: { files: "添加文件", folder: "添加文件夹" },
  confirmTitle: "确认上传",
  target: "上传到",
  targetPath: (name: string) => `云盘 / ${name}`,
  root: "根目录",
  change: "更改",
  chooseTarget: "选择上传位置",
  useTarget: "上传到此处",
  sources: "待上传来源",
  selection: (items: number, files: number, size: string) => `已选择 ${items} 项 / 展开 ${files} 个文件 / 共 ${size}`,
  fileCount: (count: number) => `${count} 个文件`,
  conflicts: "遇到同名文件会先询问，已有文件不会被覆盖。",
  conflict: {
    dialogTitle: "存在同名文件",
    title: (name: string) => `发现已上传的同名文件 ${name}，您希望如何处理？`,
    titleMany: (name: string, count: number) => `发现已上传的同名文件 ${name} 等 ${count} 项，您希望如何处理？`,
    description: "请选择如何处理同名文件。",
    cancel: "取消上传",
    keepBoth: "保留两者",
    skip: "跳过这些文件",
    allSkipped: "已跳过同名文件，未上传任何内容",
  },
  emptyDirectories: "空文件夹不会在云端创建。",
  removeItem: (name: string) => `移除 ${name}`,
  start: (count: number) => `开始上传 ${count} 个文件`,
  startImmediate: "开始上传",
  largeSelection: (folders: number, files: string, size: string, scanning: boolean) =>
    scanning
      ? `${folders} 个文件夹 · 已统计 ${files} 个文件 · ${size}（统计中…）`
      : `${folders} 个文件夹 · ${files} 个文件 · ${size}`,
  folderMoreSummary: (count: number, first: string, last: string) =>
    `其余 ${count} 个文件夹（${first} 至 ${last}）`,
  scanningCounts: "正在统计…",
  spaceWarning: (uploadSize: string, freeSize: string) =>
    `本次共 ${uploadSize}，云盘剩余 ${freeSize}，可能放不下全部文件。放不下时会停下并提示你。`,
  cancel: "取消",
  close: "关闭",
  accepted: (count: number) => `已接纳 ${count} 项`,
  acceptedAnnouncement: (count: number) => `已加入上传队列 ${count} 项`,
  rejected: (count: number) => `未接纳 ${count} 项`,
  unknownCount: (count: number) => `待核对 ${count} 项`,
  rejections: "未接纳原因",
  all: "全部",
  failed: "失败",
  active: "未完成",
  kindFilterLabel: "按上传类型筛选",
  folderKind: (count: string) => `文件夹 ${count}`,
  singleFileKind: (count: string) => `单独文件 ${count}`,
  hashing: "正在校验",
  running: "上传中",
  folderSummaryAria: "上传总览",
  folderSummaryProgress: "总上传进度",
  folderListAria: "上传文件夹列表",
  folderSummaryProgressTitle: (currentFolder: string, totalFolders: string, filesDone: string, filesTotal: string | null) =>
    filesTotal !== null
      ? `第 ${currentFolder} / ${totalFolders} 个文件夹 · ${filesDone} / ${filesTotal} 个文件`
      : `第 ${currentFolder} / ${totalFolders} 个文件夹 · 已上传 ${filesDone} 个文件`,
  folderSummaryDoneTitle: (totalFolders: string, filesDone: string, filesFailed: string | null) =>
    filesFailed !== null
      ? `已完成 · ${totalFolders} 个文件夹 · ${filesDone} 个文件 · ${filesFailed} 个没有上传`
      : `已完成 · ${totalFolders} 个文件夹 · ${filesDone} 个文件`,
  singleFiles: (count: string) => `${count} 个单独文件`,
  clearCompleted: "清除已完成",
  etaHoursMinutes: (hours: number, minutes: number) => `约剩 ${hours} 小时 ${minutes} 分`,
  etaMinutes: (minutes: number) => `约剩 ${minutes} 分`,
  etaSeconds: (seconds: number) => `约剩 ${seconds} 秒`,
  gateSlowed: (countdown: string) => `服务器要求放慢速度，${countdown} 后自动继续`,
  gateSlowedResuming: "服务器要求放慢速度，即将继续",
  gateSlowedNoTimer: "服务器要求放慢速度，稍后自动继续",
  gateNetwork: "网络中断，恢复后自动继续",
  gateSpace: (filesDone: string) => `云盘空间不足，已停下。已上传 ${filesDone} 个文件，剩下的还在队列里。`,
  gateTraffic: (filesDone: string) => `本月上传流量已用完，已停下。已上传 ${filesDone} 个文件，剩下的还在队列里。`,
  gateDaily: (countdown: string) => `今日上传任务数已达上限，${countdown} 后自动继续`,
  gateDailyResuming: "今日上传任务数已达上限，即将继续",
  gateDailyNoTimer: "今日上传任务数已达上限，已停下",
  folderDoneFiles: (count: string) => `${count} 个文件 · 已完成`,
  folderFailedFiles: (count: string) => `${count} 个没有上传`,
  folderWaiting: (filesTotal: string | null) =>
    filesTotal !== null ? `等待中 · ${filesTotal} 个文件` : "等待中",
  folderWaitingPart: (ratio: string) => `等待中 · ${ratio}`,
  folderCounting: (filesTotal: string | null) =>
    filesTotal !== null ? `正在统计 · ${filesTotal} 个文件` : "正在统计…",
  folderSlowedRow: "已暂停片刻",
  folderOfflineRow: "等待网络",
  folderStoppedRow: "已停下",
  folderPausedRow: "已暂停",
  openFolder: "打开文件夹",
  viewFiles: "查看文件",
  viewFilesLabel: (name: string) => `查看文件 ${name}`,
  backToList: "返回",
  fileFilterGroupLabel: "筛选文件夹内的文件",
  fileFilterSending: "正在传",
  fileFilterWaiting: "等待",
  fileFilterDone: "已完成",
  fileFilterFailed: "失败",
  fileFilterEmpty: "没有这类文件",
  sourceUnreadableNote: "电脑上的这个文件夹打不开了，看不到其他文件",
  fileWaiting: "等待中",
  filePaused: "已暂停",
  fileDone: "已完成",
  fileListAria: (name: string) => `${name} 文件列表`,
  fileSummaryAria: "文件夹上传总览",
  folderFilesCountTitle: (done: string, total: string | null) =>
    total !== null ? `${done} / ${total} 个文件` : `已上传 ${done} 个文件`,
  folderFilesDoneTitle: (done: string, failed: string | null) =>
    failed !== null
      ? `已完成 · ${done} 个文件 · ${failed} 个没有上传`
      : `已完成 · ${done} 个文件`,
  cancelJob: (name: string) => `取消 ${name}`,
  pauseJob: (name: string) => `暂停 ${name}`,
  resumeJob: (name: string) => `继续 ${name}`,
  failureReason: (reason: string): string => {
    const code = reason.startsWith("failure_limit:") ? reason.slice("failure_limit:".length) : reason;
    return FILE_FAILURE_REASONS[code] ?? "文件上传失败";
  },
  jobReason: (reason: string | null): string => {
    if (!reason) return "上传失败";
    const code = reason.startsWith("failure_limit:") ? reason.slice("failure_limit:".length) : reason;
    return JOB_STOP_REASONS[code] ?? "上传失败";
  },
  empty: "暂无上传任务",
  emptyDescription: "从文件页选择需要上传的文件或文件夹。",
  retryFailed: "重试失败项",
  reselect: "重新选择此项",
  reconcile: "核对状态",
  reconcileConfirmed: "已核对，上传完成。",
  reconcileUnknown: "上传结果仍待核对。",
  reconcileFailed: "已核对，这项上传未完成。",
  removeTitle: "移除上传任务？",
  removeDescription: "任务会从队列移除，未上传完的部分不会保留。",
  removeSafety: "本地文件和已创建的云文件均不受影响。",
  keep: "保留任务",
  remove: "移除任务",
  droppedToast: (count: number) => `已添加 ${count} 个上传`,
  drop: {
    title: (folderName: string) => `松开以上传到「${folderName}」`,
    view: "查看",
    busyConflict: "请先处理当前的同名文件提示，再拖入新的内容",
    busyStarting: "正在加入上传队列，请稍后再拖入",
  },
  errorKey: (code: string) => ({
    ...DRIVE_SPACE_MESSAGE_KEYS,
    folder_job_exists: "upload.folder_job_exists",
    upload_limit_exceeded: "upload.limit_exceeded",
    source_unreadable: "upload.source_unreadable",
    source_changed: "upload.source_changed",
    invalid_input: "ipc.invalid_input",
    storage_failed: "transfer.storage_failed",
  }[code] ?? "ipc.failed"),
} as const;
