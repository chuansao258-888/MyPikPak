export const logout = {
  title: "退出登录？",
  confirmBody: (count: number) => `退出后将暂停 ${count} 个本地传输。云下载任务不受影响。`,
  confirmBodyZero: "本地传输已结束，确认退出登录？",
  cancel: "取消",
  confirm: "退出登录",
  unknownTitle: "本地传输状态未知",
  unknownBody: "无法确认本地传输状态。退出后本地传输可能会中断。",
  exitAnyway: "仍要退出",
  failure: "退出未完成，请重试",
  retryAction: "重试退出",
} as const;
