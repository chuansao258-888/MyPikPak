import { useEffect, useRef, useState } from "react";
import { Button, Dialog, FormField } from "../../../components";
import { parseDrivePortError, type DrivePortError } from "../../files";
import { zhCN } from "../../../locales/zh-CN";
import type { ShareResolveOutcome } from "../state/types";

export interface ShareCodePrefill {
  code: string;
  passcode: string | null;
}

export interface ShareCodeDialogProps {
  open: boolean;
  sessionId: string;
  resolve(input: { shareCode: string; passcode?: string | null; expectedSessionId: string }): Promise<ShareResolveOutcome>;
  originElement: HTMLElement | null;
  /** CLIP-1b: clipboard share detection prefill (code + passcode fields). */
  prefill?: ShareCodePrefill | null;
  onClose(): void;
  /** Valid code: the dialog closes and the shell routes to the M6 155 preview. */
  onValid(code: string, passcode: string | null): void;
  onSessionChanged(error: DrivePortError, sessionId: string): void;
}

/**
 * 100/249 · 查看分享码 (M7-D03): a physically separate entry. Normal search
 * never reaches ShareService; invalid or expired codes keep the draft in
 * place and never route; `passcode_required` unlocks inside this dialog.
 */
export function ShareCodeDialog({
  open,
  sessionId,
  resolve,
  originElement,
  prefill,
  onClose,
  onValid,
  onSessionChanged,
}: ShareCodeDialogProps) {
  const [code, setCode] = useState("");
  const [passcode, setPasscode] = useState("");
  const [needsPasscode, setNeedsPasscode] = useState(false);
  const [codeError, setCodeError] = useState<string | null>(null);
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const scope = useRef(0);

  useEffect(() => {
    if (!open) return;
    scope.current += 1;
    setCode(prefill?.code ?? "");
    setPasscode(prefill?.passcode ?? "");
    setNeedsPasscode(Boolean(prefill?.passcode));
    setCodeError(null);
    setPasscodeError(null);
    setBusy(false);
    running.current = false;
  }, [open, prefill]);

  const submit = async () => {
    if (running.current) return;
    const trimmed = code.trim();
    if (!trimmed) {
      setNeedsPasscode(false);
      setCodeError(zhCN.search.shareCodeRequired);
      return;
    }
    const expected = scope.current;
    running.current = true;
    setBusy(true);
    setCodeError(null);
    setPasscodeError(null);
    try {
      const value = await resolve({
        shareCode: trimmed,
        passcode: passcode.trim() || null,
        expectedSessionId: sessionId,
      });
      if (scope.current !== expected || !open) return;
      if (value.status === "ok") {
        onValid(trimmed, passcode.trim() || null);
        return;
      }
      if (value.status === "passcode_required") {
        setNeedsPasscode(true);
        setPasscodeError(zhCN.search.sharePasscodeRequired);
        return;
      }
      // Invalid/expired/revoked/not_found: field-level error, draft kept, no routing.
      setNeedsPasscode(false);
      setCodeError(zhCN.search.shareCodeUnavailable);
    } catch (raw) {
      if (scope.current !== expected || !open) return;
      const error = parseDrivePortError(raw);
      if (error.code === "session_changed") {
        onSessionChanged(error, sessionId);
        return;
      }
      if (error.code === "passcode_invalid") {
        setPasscodeError(zhCN.search.sharePasscodeInvalid);
        return;
      }
      setCodeError(zhCN.search.shareCodeUnavailable);
    } finally {
      if (running.current && scope.current === expected) {
        running.current = false;
        setBusy(false);
      }
    }
  };

  return (
    <Dialog open={open} labelledBy="mp-share-code-title" className="mp-share-code" originElement={originElement}
      dismissOnMask={!busy} closeDisabled={busy} onClose={onClose}>
      <header className="mp-dialog-header">
        <h2 id="mp-share-code-title">{zhCN.search.shareCodeTitle}</h2>
      </header>
      <div className="mp-dialog-body" onKeyDown={(event) => {
        if (event.key === "Enter" && (event.target as HTMLElement).tagName === "INPUT"
          && !event.nativeEvent.isComposing) {
          event.preventDefault();
          void submit();
        }
      }}>
        <p className="mp-dialog-desc">{zhCN.search.shareCodeDescription}</p>
        <FormField
          label={zhCN.search.shareCodeField}
          value={code}
          error={codeError}
          onChange={(value) => {
            setCode(value);
            if (codeError) setCodeError(null);
          }}
        />
        {needsPasscode ? (
          <FormField
            label={zhCN.search.sharePasscodeField}
            value={passcode}
            error={passcodeError}
            onChange={(value) => {
              setPasscode(value);
              if (passcodeError) setPasscodeError(null);
            }}
          />
        ) : null}
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" disabled={busy} onClick={onClose}>
          <span>{zhCN.search.cancel}</span>
        </Button>
        <Button variant="primary" disabled={busy} onClick={() => { void submit(); }}>
          {busy ? zhCN.search.shareCodeBusy : zhCN.search.shareCodeConfirm}
        </Button>
      </footer>
    </Dialog>
  );
}
