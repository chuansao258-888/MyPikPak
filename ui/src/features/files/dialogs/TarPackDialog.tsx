import { useEffect, useState } from "react";
import { Button, Dialog, FormField, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export function validateTarFileName(value: string): string | null {
  const name = value.trim();
  if (!name || /[\x00-\x1f/\\<>:"|?*]/.test(name) || name === "." || name === ".." || /[. ]$/.test(name)) {
    return zhCN.files.tarNameInvalid;
  }
  const finalName = /\.tar$/i.test(name) ? name : `${name}.tar`;
  return [...finalName].reduce((units, char) => units + char.length, 0) > 200 ? zhCN.files.tarNameInvalid : null;
}

export function TarPackDialog({ open, busy, originElement, nameEditable = true, errorText = null, onEdit, onClose, onSubmit }: {
  open: boolean; busy: boolean; originElement: HTMLElement | null; nameEditable?: boolean; errorText?: string | null;
  onEdit?: () => void; onClose: () => void; onSubmit: (fileName: string) => void;
}) {
  const [draft, setDraft] = useState<string>(zhCN.files.tarDefaultName);
  const [touched, setTouched] = useState(false);
  useEffect(() => { if (open) { setDraft(zhCN.files.tarDefaultName); setTouched(false); } }, [open]);
  const error = validateTarFileName(draft);
  return <Dialog open={open} closeDisabled={busy} dismissOnMask={!busy} labelledBy="tar-pack-title" className="mp-name-dialog-create" originElement={originElement} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="tar-pack-title">{zhCN.files.tarDialogTitle}</h2></header>
    <div className="mp-dialog-body">{nameEditable ? <FormField label={zhCN.files.tarFileNameLabel} value={draft} autoFocus error={errorText ?? (touched ? error : null)}
      onEnter={() => { if (!busy && error === null) onSubmit(draft.trim()); }}
      onChange={(value) => { onEdit?.(); setDraft(value); setTouched(true); }} /> : <>
        <p className="mp-dialog-desc mp-tar-server-name-hint">{zhCN.files.tarServerNameHint}</p>
        {errorText ? <InlineNotice tone="error" message={errorText} /> : null}
      </>}</div>
    <footer className="mp-dialog-footer">
      <Button variant="secondary" data-dialog-cancel disabled={busy}>{zhCN.files.cancelLabel}</Button>
      <Button data-dialog-confirm variant="primary" pending={busy} disabled={busy || (nameEditable && error !== null)} onClick={() => onSubmit(nameEditable ? draft.trim() : "")}>{zhCN.files.tarConfirm}</Button>
    </footer>
  </Dialog>;
}
