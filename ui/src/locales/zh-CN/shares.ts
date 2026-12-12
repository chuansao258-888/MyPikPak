// CONS-R8 (SEL-A06): the one verb for this action is 取消分享 (official client wording).
// Every entry point, the T4 confirm dialog and the success feedback share these strings.
export const shareTexts = {
  revokeAction: "取消分享",
  revokeRowAction: (name: string) => `取消分享 ${name}`,
  revokeSuccess: "已取消分享",
  revokeConfirmTitle: (count: number) => `取消 ${count} 个分享？`,
  revokeConfirmBody: "取消后原链接失效；源文件不受影响。",
  keepAction: "保留",
  retryAction: "重试",
  loadFailedTitle: "无法读取分享列表",
};

export const shareErrors: Record<string, string> = {
  "share.not_found": "该分享已不可用，请刷新列表。",
  "share.passcode_required": "请输入分享提取码。",
  "share.passcode_invalid": "提取码不正确，请重新输入。",
  "share.mutation_unknown": "分享操作结果未知，请重新核对。",
  "share.mutation_failed": "分享操作未完成，请重试。",
  "share.confirmation_invalidated": "取消分享的确认已失效，请重新确认。",
  "share.operation_not_found": "核对记录已失效，请重新读取分享或目标文件夹。",
  "share.pagination_limit": "已达到分享分页上限，请重新读取。",
  "share.load_failed": "无法读取分享列表，请重试。",
  "share.append_failed": "加载下一页失败，已保留当前条目。",
  "share.details_failed": "无法读取分享详情，请重试。",
  "share.resolve_failed": "无法读取该分享，请重试。",
  "share.reconcile_failed": "暂时无法核对结果，请重试。",
};
