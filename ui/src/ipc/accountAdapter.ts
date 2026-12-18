import type { AccountPort, AccountQuotaSummary, AccountSecuritySummary, QuotaUsage } from "../features/account";
import { callIpc } from "./client";
import { commands } from "./commands";
import { type AccountQuotaDto_Serialize as IpcAccountQuotaDto, type AccountSecuritySummaryDto_Serialize as IpcAccountSecuritySummaryDto } from "./generated/bindings";

function mapUsage(used: number | null, total: number | null): QuotaUsage | null {
  if (used === null || total === null) return null;
  return { usedBytes: used, totalBytes: total };
}

export function mapAccountQuotaDto(raw: IpcAccountQuotaDto | null): AccountQuotaSummary | null {
  if (!raw) return null;
  const storage = mapUsage(raw.spaceUsedBytes, raw.spaceTotalBytes);
  const transfer = mapUsage(raw.transferQuotaUsedBytes, raw.transferQuotaTotalBytes);
  if (storage === null && transfer === null) return null;
  return { storage, transfer };
}

export function mapAccountSummaryDto(dto: IpcAccountSecuritySummaryDto): AccountSecuritySummary {
  return {
    accountLabel: dto.accountLabel,
    tierLabel: dto.tierLabel ?? null,
    passwordSet: dto.passwordSet ?? null,
    phoneMasked: dto.phoneMasked ?? null,
    emailMasked: dto.emailMasked ?? null,
    facebookLabel: dto.facebookLabel ?? null,
    integrations: {
      mcp: dto.integrations.mcp ?? null,
      thirdParty: dto.integrations.thirdParty ?? null,
      accessTokens: dto.integrations.accessTokens ?? null,
    },
    quota: mapAccountQuotaDto(dto.quota),
    summaryAvailable: dto.summaryAvailable,
  };
}

export function createAccountAdapter(): { accountPort: AccountPort } {
  const accountPort: AccountPort = {
    async getSecuritySummary({ expectedSessionId }) {
      const dto = await callIpc("account_get_security_summary", () => commands.accountGetSecuritySummary({ expectedSessionId }));
      return mapAccountSummaryDto(dto);
    },
  };
  return { accountPort };
}
