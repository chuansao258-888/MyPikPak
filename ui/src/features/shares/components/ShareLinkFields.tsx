import { Button, Icon } from "../../../components";
import type { ShareDetail, SharePort } from "../state/types";

export function ShareLinkFields({ detail, copy }: {
  detail: ShareDetail;
  copy: (kind: "link" | "password" | "both") => void;
}) {
  return <>
    <div className="mp-share-field">
      <span>分享链接</span>
      <div className="mp-share-value">
        <input className="mp-share-link" aria-label="分享链接" title={detail.shareUrl} dir="rtl" readOnly
          value={detail.shareUrl} onClick={(event) => event.currentTarget.select()} />
        <Button variant="secondary" aria-label="复制链接" onClick={() => copy("link")}><Icon name="copy" /></Button>
      </div>
    </div>
    {detail.passcode ? <div className="mp-share-field mp-share-passcode">
      <span>密码</span>
      <div className="mp-share-value">
        <input aria-label="分享密码" readOnly value={detail.passcode} />
        <Button variant="secondary" aria-label="复制密码" onClick={() => copy("password")}><Icon name="copy" /></Button>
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
