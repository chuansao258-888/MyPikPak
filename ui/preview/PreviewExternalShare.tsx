import { useMemo, useState } from "react";
import brandMarkImg from "../src/assets/mypikpak-mark.png";
import wallpaperImg from "../src/assets/wallpaper";
import { AppShell, SpaceNoticeContext, Toast, type SpaceNoticeContextValue } from "../src/components";
import { useQuotaDialog } from "../src/app/hooks/useQuotaDialog";
import { spaceShortfall } from "../src/domain/driveSpace";
import { QuotaDialog } from "../src/features/account";
import { ExternalSharePage } from "../src/features/shares";
import { zhCN } from "../src/locales/zh-CN";
import type { SharePort } from "../src/features/shares/state/types";

const GIB = 1024 ** 3;
const QUOTA = { usedBytes: 940 * GIB, totalBytes: 1000 * GIB };

/** The standalone external-share preview with the workspace's space notice entry. */
export function PreviewExternalShare({ port, onBack }: { port: SharePort; onBack: () => void }) {
  const quota = useQuotaDialog("share-preview");
  const [revision, setRevision] = useState(0);
  const [feedback, setFeedback] = useState<{ key: number; message: string; action: { label: string; onClick: () => void } } | null>(null);
  const value = useMemo<SpaceNoticeContextValue>(() => ({
    openQuota: quota.openQuota,
    refreshSpace: () => undefined,
    shortfall: (needBytes) => spaceShortfall(needBytes, QUOTA),
  }), [quota.openQuota]);

  return <SpaceNoticeContext.Provider value={value}>
    <AppShell wallpaperSrc={wallpaperImg} brandName={zhCN.brandName} brandLogoSrc={brandMarkImg}
      navAriaLabel={zhCN.shell.navAriaLabel} toolbarAriaLabel={zhCN.shell.toolbarAriaLabel}
      navItems={[{ id: "files", label: zhCN.shell.navAllFiles, icon: "grid", active: false, onSelect: onBack }]}
      transitionKey="share-preview">
      <div data-content-revision={revision}>
        <ExternalSharePage sessionId="share-preview" shareCode="DEMO-external" port={port}
          listFolders={async ({ parentId }) => ({ items: parentId === null ? [{ id: "travel", name: "旅行照片" }] : [], nextCursor: null })}
          onBack={onBack} onContentRevision={() => setRevision((n) => n + 1)}
          onPublishFeedback={(message, action) => setFeedback((previous) => ({ key: (previous?.key ?? 0) + 1, message, action }))} />
      </div>
      {feedback ? <Toast key={feedback.key} message={feedback.message}
        action={feedback.action} onDone={() => setFeedback(null)} /> : null}
    </AppShell>
    {quota.quotaRequest ? (
      <QuotaDialog open quota={{ storage: QUOTA, transfer: null }}
        originElement={quota.quotaRequest.origin} onClose={quota.closeQuota} />
    ) : null}
  </SpaceNoticeContext.Provider>;
}
