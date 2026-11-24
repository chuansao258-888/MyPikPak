export const shell = {
  navShares: "我的分享",
  navAriaLabel: "主导航",
  toolbarAriaLabel: "工作台工具栏",
  navAllFiles: "全部文件",
  navRecent: "最近添加",
  navStarred: "已加星标",
  navTransfers: "传输",
  navTransfersSubtitle: "PC 上的下载",
  navTrash: "回收站",
  logout: "退出登录",
  logoutAccount: (account: string) => `退出登录（${account}）`,
  activeCount: (count: number) => `${count} 个进行中`,
} as const;
