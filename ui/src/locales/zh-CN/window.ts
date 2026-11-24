export const window = {
  title: "退出 MyPikPak？",
  body: (count: number) => `还有 ${count} 个传输任务未完成。退出会中断它们，下次启动后可继续。`,
  unknownBody: "无法确认传输状态，退出可能会中断正在进行的传输。",
  cancel: "取消",
  confirm: "退出",
} as const;
