import { useEffect } from "react";
import { AccountDialog, useAccountSummary, type AccountPort, type AccountSummaryState } from "../../src/features/account";

export interface AccountPanelHostProps {
  port: AccountPort;
  sessionId?: string;
  open?: boolean;
  enabled?: boolean;
  onStateChange?: (state: AccountSummaryState) => void;
  onClose?: () => void;
  onRequestLogout?: (origin: HTMLElement | null) => void;
}

/**
 * ACC-Q02 host: mirrors App -> WorkspaceDialogs -> AccountDialog, so the dialog always
 * reads the app-level summary state. `open` flips mount/unmount exactly like the app.
 */
export function AccountPanelHost({
  port,
  sessionId = "s1",
  open = true,
  enabled = true,
  onStateChange,
  onClose,
  onRequestLogout,
}: AccountPanelHostProps) {
  const { summary, loading, error, loadSummary } = useAccountSummary(port, sessionId, enabled);
  const summaryState: AccountSummaryState = { summary, loading, error, reload: loadSummary };
  useEffect(() => { onStateChange?.(summaryState); });

  if (!open) return null;
  return (
    <AccountDialog
      open
      sessionId={sessionId}
      accountLabel="测试账号"
      port={port}
      summaryState={summaryState}
      onClose={onClose ?? (() => {})}
      onRequestLogout={onRequestLogout ?? (() => {})}
    />
  );
}
