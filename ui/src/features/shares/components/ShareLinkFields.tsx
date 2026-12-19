import { Icon, IconButton, Input } from "../../../components";
import { shares } from "../../../locales/zh-CN/shares";
import type { ShareDetail, SharePort } from "../state/types";

export function ShareLinkFields({ detail, copy }: {
  detail: ShareDetail;
  copy: (kind: "link" | "password" | "both") => void;
}) {
  return <>
    <div className="mp-share-field">
      <span>{shares.linkFields.linkLabel}</span>
      <div className="mp-share-value">
        <Input className="mp-share-link mp-text-truncate" aria-label={shares.linkFields.linkLabel} title={detail.shareUrl} readOnly
          value={detail.shareUrl} onClick={(event) => event.currentTarget.select()} />
        <IconButton size="md" label={shares.copyLink} onClick={() => copy("link")}><Icon name="copy" /></IconButton>
      </div>
    </div>
    {detail.passcode ? <div className="mp-share-field mp-share-passcode">
      <span>{shares.linkFields.passcodeLabel}</span>
      <div className="mp-share-value">
        <Input aria-label={shares.linkFields.passcodeAria} readOnly value={detail.passcode} />
        <IconButton size="md" label={shares.copyPasscode} onClick={() => copy("password")}><Icon name="copy" /></IconButton>
      </div>
    </div> : null}
  </>;
}

export function copyShare(port: Pick<SharePort, "copyLink">, sessionId: string, detail: ShareDetail, kind: "link" | "password" | "both"): Promise<{ copied: boolean }> {
  return port.copyLink({
    expectedSessionId: sessionId,
    shareUrl: kind === "password" ? "" : detail.shareUrl,
    passcode: kind === "link" ? null : detail.passcode,
  });
}
