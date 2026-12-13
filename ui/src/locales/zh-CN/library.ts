export const library = {
  title: "影库",
  emptyTitle: "影库里还没有作品",
  emptyDescription: "选择存放作品的云盘文件夹，影库会自动识别里面的作品。也可以在全部文件里右键文件夹，选「导入到影库」。",
  import: "导入…",
  importFromCloud: "从云盘导入…",
  manageRoots: "管理影库文件夹",
  noRoots: "还没有影库文件夹",
  importToLibrary: "导入到影库",
  importedRoots: (count: number) => `已导入 ${count} 个文件夹`,
  discoveredWorks: (works: number, unscraped: number) => `发现 ${works} 部作品，${unscraped} 部未刮削`,
  mergeNotice: (count: number) => `将合并 ${count} 个已有文件夹`,
} as const;
