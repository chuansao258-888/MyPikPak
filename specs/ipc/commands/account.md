# Account commands

Account commands are restricted to the `workspace` window and fenced by `expectedSessionId`.

| Command | Input | Output |
| --- | --- | --- |
| `account_get_security_summary` | `{ expectedSessionId }` | `AccountSecuritySummary` |

`AccountSecuritySummary` contains `accountLabel`, optional `tierLabel`, `passwordSet`, `phoneMasked`, `emailMasked`, `facebookLabel`, `integrations` (`webdav`, `mcp`, `thirdParty`, `accessTokens`), optional `quota` (`spaceUsedBytes`, `spaceTotalBytes`, `transferQuotaUsedBytes`, `transferQuotaTotalBytes`), and `summaryAvailable`.

When `account.summary.get` is disabled or no remote adapter is wired, `account_get_security_summary` returns the current session's `accountLabel` with `summaryAvailable: false` and all optional fields `null` (never substituting `0`). Raw phone numbers and emails are masked in core and never leave core.
