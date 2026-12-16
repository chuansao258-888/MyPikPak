/** DESIGN CONS-R8: site-wide fixed action verbs (one action, one word). */
export const verbs = {
  moveToTrash: "移到回收站",
  cancelShare: "取消分享",
  deleteRecord: "删除记录",
  retry: "重试",
} as const;

export type ActionVerb = keyof typeof verbs;
