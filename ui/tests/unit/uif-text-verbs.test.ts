import { describe, expect, it } from "vitest";
import { verbs } from "../../src/locales/zh-CN/verbs";

describe("uif_r27_verbs", () => {
  it("verbs_table_complete", () => {
    expect(verbs).toEqual({
      moveToTrash: "移到回收站",
      cancelShare: "取消分享",
      deleteRecord: "删除记录",
      retry: "重试",
    });
    expect(Object.keys(verbs).sort()).toEqual([
      "cancelShare",
      "deleteRecord",
      "moveToTrash",
      "retry",
    ]);
  });
});
