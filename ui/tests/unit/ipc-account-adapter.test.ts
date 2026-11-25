import { beforeEach, describe, expect, it, vi } from "vitest";
import { createAccountAdapter, mapAccountQuotaDto } from "../../src/ipc/accountAdapter";

const mockCommands = vi.hoisted(() => ({
  accountGetSecuritySummary: vi.fn(),
}));

vi.mock("../../src/ipc/generated/bindings", () => ({
  commands: mockCommands,
}));

describe("accountAdapter", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("maps AccountSecuritySummaryDto and omits openWebManagement", async () => {
    mockCommands.accountGetSecuritySummary.mockResolvedValue({
      accountLabel: "测试账号",
      tierLabel: "高级会员",
      passwordSet: true,
      phoneMasked: "138****8888",
      emailMasked: "a***@b.com",
      facebookLabel: null,
      integrations: { webdav: "只读可用", mcp: null, thirdParty: null, accessTokens: null },
      quota: {
        spaceUsedBytes: 100,
        spaceTotalBytes: 1000,
        transferQuotaUsedBytes: 50,
        transferQuotaTotalBytes: 500,
      },
      summaryAvailable: true,
    });

    const { accountPort } = createAccountAdapter();
    expect(accountPort.openWebManagement).toBeUndefined();

    const summary = await accountPort.getSecuritySummary({ expectedSessionId: "s1" });
    expect(summary.accountLabel).toBe("测试账号");
    expect(summary.quota).toEqual({
      storage: { usedBytes: 100, totalBytes: 1000 },
      transfer: { usedBytes: 50, totalBytes: 500 },
    });
  });

  it("maps quota usage to null when either side is null, and null when both are null", () => {
    expect(mapAccountQuotaDto(null)).toBeNull();
    expect(
      mapAccountQuotaDto({
        spaceUsedBytes: 100,
        spaceTotalBytes: null,
        transferQuotaUsedBytes: null,
        transferQuotaTotalBytes: 500,
      }),
    ).toBeNull();
    expect(
      mapAccountQuotaDto({
        spaceUsedBytes: 100,
        spaceTotalBytes: 1000,
        transferQuotaUsedBytes: 50,
        transferQuotaTotalBytes: null,
      }),
    ).toEqual({
      storage: { usedBytes: 100, totalBytes: 1000 },
      transfer: null,
    });
  });
});
