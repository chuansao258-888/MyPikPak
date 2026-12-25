import { Button, Dialog, FormField } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.archive;

export function ArchivePasswordDialog({ passwordOpen, unlocking, passwordInput, passwordError,
  setPasswordOpen, setPasswordInput, setPasswordError, submitPassword }: {
  passwordOpen: boolean;
  unlocking: boolean;
  passwordInput: string;
  passwordError: string | null;
  setPasswordOpen: (value: boolean) => void;
  setPasswordInput: (value: string) => void;
  setPasswordError: (value: string | null) => void;
  submitPassword: () => void;
}) {
  return (
    <Dialog open={passwordOpen} labelledBy="archive-password-title" closeLabel={zhCN.common.close} className="mp-archive-password"
      title={<h2 id="archive-password-title">{labels.passwordTitle}</h2>}
      originElement={null} closeDisabled={unlocking} pending={unlocking} dirty={passwordInput.length > 0} onClose={() => {
        setPasswordOpen(false);
        setPasswordInput("");
        setPasswordError(null);
      }}>
      <div className="mp-dialog-body">
        <p>{labels.passwordHint}</p>
        <FormField label={labels.passwordLabel} type="password" value={passwordInput}
          autoFocus error={passwordError}
          onEnter={() => { if (passwordInput.length > 0 && !unlocking) submitPassword(); }}
          onChange={(value) => {
            setPasswordInput(value);
            if (passwordError) setPasswordError(null);
          }} />
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel>{labels.cancel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={passwordInput.length === 0 || unlocking}
          onClick={submitPassword}>{labels.passwordSubmit}</Button>
      </footer>
    </Dialog>
  );
}
