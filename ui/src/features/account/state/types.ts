export interface QuotaUsage {
  usedBytes: number;
  totalBytes: number;
}

export interface AccountQuotaSummary {
  storage: QuotaUsage | null;
  transfer: QuotaUsage | null;
  cloudDownloadCount?: { used: number; total: number } | null;
  offlineSpace?: QuotaUsage | null;
}

export interface AccountIntegrations {
  webdav: string | null;
  mcp: string | null;
  thirdParty: string | null;
  accessTokens: string | null;
}

export interface AccountSecuritySummary {
  accountLabel: string;
  tierLabel: string | null;
  passwordSet: boolean | null;
  phoneMasked: string | null;
  emailMasked: string | null;
  facebookLabel: string | null;
  integrations: AccountIntegrations;
  quota: AccountQuotaSummary | null;
  summaryAvailable: boolean;
}

/** ACC-Q02: the single app-level summary state the account dialog reads instead of its own copy. */
export interface AccountSummaryState {
  summary: AccountSecuritySummary | null;
  loading: boolean;
  error: boolean;
  reload: () => Promise<void>;
}

export interface AccountPort {
  getSecuritySummary(input: { expectedSessionId: string }): Promise<AccountSecuritySummary>;
  openWebManagement?(input: { expectedSessionId: string }): Promise<void>;
}
