import { useEffect, useRef, useState, type ClipboardEvent } from "react";
import { Button, Dialog, FormField } from "../../../components";
import { parseSharePaste } from "../../../domain/clipboard";
import { parseDrivePortError, type DrivePortError } from "../../files";
import { zhCN } from "../../../locales/zh-CN";
import type { ShareResolveOutcome } from "../state/types";

export interface ShareCodeDialogProps {
  open: boolean;
  sessionId: string;
  resolve(input: { shareCode: string; passcode?: string | null; expectedSessionId: string }): Promise<ShareResolveOutcome>;
  originElement: HTMLElement | null;
  onClose(): void;
  /** Valid code: the dialog closes and the shell routes to the M6 155 preview. */
  onValid(code: string, passcode: string | null): void;
  onSessionChanged(error: DrivePortError, sessionId: string): void;
}

/**
 * 100/249 · 打开分享 (M7-D03, LC-115 R5): a physically separate entry with both
 * share code/link and optional passcode fields visible from the start.
 */
export function ShareCodeDialog({
  open,
  sessionId,
  resolve,
  originElement,
  onClose,
  onValid,
  onSessionChanged,
}: ShareCodeDialogProps) {
  const [code, setCode] = useState("");
  const [passcode, setPasscode] = useState("");
  const [codeError, setCodeError] = useState<string | null>(null);
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const scope = useRef(0);
  const passcodeInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    scope.current += 1;
    setCode("");
    setPasscode("");
    setCodeError(null);
    setPasscodeError(null);
    setBusy(false);
    running.current = false;
  }, [open]);

  const applyPastedShare = (text: string): boolean => {
    const parsed = parseSharePaste(text, zhCN.clipboard.sharePasscodeLabels);
    if (!parsed) return false;
    setCode(parsed.code);
    if (codeError) setCodeError(null);
    if (parsed.passcode) {
      setPasscode(parsed.passcode);
      if (passcodeError) setPasscodeError(null);
    }
    return true;
  };

  const handleCodePaste = (event: ClipboardEvent<HTMLInputElement>) => {
    const text = event.clipboardData?.getData("text");
    if (!text) return;
    if (applyPastedShare(text)) {
      event.preventDefault();
    }
  };

  const handleCodeChange = (value: string) => {
    if (applyPastedShare(value)) return;
    setCode(value);
    if (codeError) setCodeError(null);
  };

  const submit = async () => {
    if (running.current) return;
    const trimmed = code.trim();
    if (!trimmed) {
      setCodeError(zhCN.search.shareCodeRequired);
      return;
    }
    const trimmedPasscode = passcode.trim() || null;
    const expected = scope.current;
    running.current = true;
    setBusy(true);
    setCodeError(null);
    setPasscodeError(null);
    try {
      const value = await resolve({
        shareCode: trimmed,
        passcode: trimmedPasscode,
        expectedSessionId: sessionId,
      });
      if (scope.current !== expected || !open) return;
      if (value.status === "ok") {
        onValid(value.shareCode ?? trimmed, trimmedPasscode);
        return;
      }
      if (value.status === "passcode_required") {
        // LC-25: a pasted link is answered with the normalized share code; keep it for the retry.
        if (value.shareCode) setCode(value.shareCode);
        setPasscodeError(zhCN.search.sharePasscodeRequired);
        passcodeInputRef.current?.focus();
        return;
      }
      // Invalid/expired/revoked/not_found: field-level error, draft kept, no routing.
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
        passcodeInputRef.current?.focus();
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
      <div className="mp-dialog-body">
        <FormField
          label={zhCN.search.shareCodeField}
          value={code}
          error={codeError}
          autoFocus
          onPaste={handleCodePaste}
          onChange={handleCodeChange}
          onEnter={() => { void submit(); }}
        />
        <FormField
          label={zhCN.search.sharePasscodeField}
          value={passcode}
          placeholder={zhCN.search.sharePasscodePlaceholder}
          error={passcodeError}
          inputRef={passcodeInputRef}
          onChange={(value) => {
            setPasscode(value);
            if (passcodeError) setPasscodeError(null);
          }}
          onEnter={() => { void submit(); }}
        />
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" disabled={busy} onClick={onClose}>
          <span>{zhCN.search.cancel}</span>
        </Button>
        <Button data-dialog-confirm variant="primary" pending={busy} onClick={() => { void submit(); }}>
          {busy ? zhCN.search.shareCodeBusy : zhCN.search.shareCodeConfirm}
        </Button>
      </footer>
    </Dialog>
  );
}
