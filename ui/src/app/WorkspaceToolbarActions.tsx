import { Button, Icon } from "../components";
import { UploadMenu } from "../features/uploads";
import { zhCN } from "../locales/zh-CN";

export function WorkspaceToolbarActions({
  cloudEnabled,
  cloudDisabled,
  restoringHint,
  onOpenCloudCreate,
  canUpload,
  uploadBusy,
  onPickUpload,
  showLogout,
  logoutPending,
  accountLabel,
  onLogout,
}: {
  cloudEnabled: boolean;
  cloudDisabled: boolean;
  restoringHint?: string;
  onOpenCloudCreate: (origin: HTMLElement) => void;
  canUpload: boolean;
  uploadBusy: boolean;
  onPickUpload: (mode: "files" | "folder") => void;
  showLogout: boolean;
  logoutPending: boolean;
  accountLabel: string;
  onLogout: (origin: HTMLElement) => void;
}) {
  return <>
    {cloudEnabled ? (
      <Button variant="secondary" className="mp-toolbar-action mp-cloud-trigger" disabled={cloudDisabled}
        title={cloudDisabled ? restoringHint : undefined}
        onClick={(event) => onOpenCloudCreate(event.currentTarget)}>
        <Icon name="download" size={20} />
        <span>{zhCN.cloud.entry}</span>
      </Button>
    ) : null}
    {canUpload ? <UploadMenu disabled={uploadBusy || cloudDisabled} title={cloudDisabled ? restoringHint : undefined} onPick={onPickUpload} /> : null}
    {showLogout ? (
      <Button variant="secondary" className="mp-toolbar-action" disabled={logoutPending}
        title={zhCN.shell.logoutAccount(accountLabel)} onClick={(event) => onLogout(event.currentTarget)}>
        <Icon name="logout" size={20} />
        <span>{zhCN.shell.logout}</span>
      </Button>
    ) : null}
  </>;
}
