import type { AccountPort, AccountSecuritySummary } from "../../src/features/account";

export type PreviewAccountMode = "default" | "partial" | "unavailable" | "quota-unavailable" | "near-full";

export interface PreviewAccountQuotaHandle {
  /** getSecuritySummary call counter, for e2e assertions (ACC-Q01). */
  calls: { getSecuritySummary: number };
  /** Preview-only quota model (ACC-Q01): every committed trash mutation shifts usedBytes
   *  by the affected items' size, so the sidebar figure visibly changes per operation. */
  shiftUsedBytes: (deltaBytes: number) => void;
}

export function createSyntheticAccountPort(
  mode: PreviewAccountMode = "default",
  webManagement = true,
  profile?: { label: string; usedBytes: number; totalBytes: number },
): { port: AccountPort; quota: PreviewAccountQuotaHandle } {
  const quota: PreviewAccountQuotaHandle = {
    calls: { getSecuritySummary: 0 },
    shiftUsedBytes: () => undefined,
  };
  let usedBytes = profile?.usedBytes ?? (mode === "near-full" ? 940 * 1024 ** 3 : 128 * 1024 ** 3);
  quota.shiftUsedBytes = (deltaBytes) => {
    usedBytes = Math.max(0, usedBytes + deltaBytes);
  };

  const port: AccountPort = {
    async getSecuritySummary(): Promise<AccountSecuritySummary> {
      quota.calls.getSecuritySummary += 1;
      if (mode === "unavailable") {
        return {
          accountLabel: "测试账号",
          tierLabel: null,
          passwordSet: null,
          phoneMasked: null,
          emailMasked: null,
          facebookLabel: null,
          integrations: {
            mcp: null,
            thirdParty: null,
            accessTokens: null,
          },
          quota: null,
          summaryAvailable: false,
        };
      }
      if (mode === "partial") {
        return {
          accountLabel: "测试账号",
          tierLabel: "高级会员",
          passwordSet: false,
          phoneMasked: null,
          emailMasked: "te***@example.com",
          facebookLabel: null,
          integrations: {
            mcp: null,
            thirdParty: null,
            accessTokens: null,
          },
          quota: {
            storage: { usedBytes, totalBytes: 1024 * 1024 ** 3 },
            transfer: null,
            cloudDownloadCount: { used: 12, total: 100 },
            offlineSpace: null,
          },
          summaryAvailable: true,
        };
      }
      if (mode === "quota-unavailable") {
        return {
          accountLabel: "测试账号",
          tierLabel: null,
          passwordSet: true,
          phoneMasked: "138****8888",
          emailMasked: null,
          facebookLabel: null,
          integrations: {
            mcp: null,
            thirdParty: null,
            accessTokens: null,
          },
          quota: null,
          summaryAvailable: true,
        };
      }
      const storage = { usedBytes, totalBytes: profile?.totalBytes ?? (mode === "near-full" ? 1000 * 1024 ** 3 : 1024 * 1024 ** 3) };
      return {
        accountLabel: profile?.label ?? "测试账号",
        tierLabel: "高级会员",
        passwordSet: true,
        phoneMasked: "138****8888",
        emailMasked: "te***@example.com",
        facebookLabel: "已绑定",
        integrations: {
          mcp: "已启用",
          thirdParty: "1 个已授权",
          accessTokens: "2 个有效令牌",
        },
        quota: {
            storage,
          transfer: { usedBytes: 42 * 1024 ** 3, totalBytes: 500 * 1024 ** 3 },
          cloudDownloadCount: { used: 12, total: 100 },
          offlineSpace: { usedBytes: 64 * 1024 ** 3, totalBytes: 512 * 1024 ** 3 },
        },
        summaryAvailable: true,
      };
    },
  };

  if (webManagement) {
    port.openWebManagement = async () => {};
  }

  return { port, quota };
}
