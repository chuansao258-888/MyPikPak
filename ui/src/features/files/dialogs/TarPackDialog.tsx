import { useEffect, useState } from "react";
import { Button, Dialog, FormField, InlineNotice, SpaceNotice } from "../../../components";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { DrivePortError } from "../state/types";

export function validateTarFileName(value: string): string | null {
  const name = value.trim();
  if (!name || /[\x00-\x1f/\\<>:"|?*]/.test(name) || name === "." || name === ".." || /[. ]$/.test(name)) {
    return zhCN.files.tarNameInvalid;
  }
  const finalName = /\.tar$/i.test(name) ? name : `${name}.tar`;
  return [...finalName].reduce((units, char) => units + char.length, 0) > 200 ? zhCN.files.tarNameInvalid : null;
}

export function TarPackDialog({ open, originElement, nameEditable = true, initialName, error = null, onEdit, onClose, onSubmit }: {
  open: boolean;
  originElement: HTMLElement | null;
  nameEditable?: boolean;
  initialName?: string;
  error?: DrivePortError | null;
  onEdit?: () => void;
  onClose: () => void;
  onSubmit: (fileName: string) => void;
}) {
  const defaultName = initialName !== undefined ? initialName : zhCN.files.tarDefaultName;
  const [draft, setDraft] = useState<string>(defaultName);
  const [touched, setTouched] = useState(false);
  useEffect(() => {
    if (open) {
      setDraft(initialName !== undefined ? initialName : zhCN.files.tarDefaultName);
      setTouched(false);
    }
  }, [open, initialName]);
  const validationError = validateTarFileName(draft);
  const space = driveSpaceCode(error);
  const errorText = error && !space ? resolveMessage(error.messageKey) : null;
  const spaceNotice = space
    ? <SpaceNotice code={space} labels={zhCN.driveSpace} fullWidth undone={zhCN.driveSpace.undone.packed} />
    : null;
  return <Dialog open={open} labelledBy="tar-pack-title" className="mp-name-dialog-create" originElement={originElement} onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="tar-pack-title">{zhCN.files.tarDialogTitle}</h2></header>
    <div className="mp-dialog-body">{nameEditable ? <><FormField label={zhCN.files.tarFileNameLabel} value={draft} autoFocus error={errorText ?? (touched ? validationError : null)}
      onEnter={() => { if (validationError === null) onSubmit(draft.trim()); }}
      onChange={(value) => { onEdit?.(); setDraft(value); setTouched(true); }} />{spaceNotice}</> : <>
        <p className="mp-dialog-desc mp-tar-server-name-hint">{zhCN.files.tarServerNameHint}</p>
        {errorText ? <InlineNotice tone="error" message={errorText} /> : null}
        {spaceNotice}
      </>}</div>
    <footer className="mp-dialog-footer">
      <Button variant="secondary" data-dialog-cancel>{zhCN.files.cancelLabel}</Button>
      <Button data-dialog-confirm variant="primary" disabled={nameEditable && validationError !== null} onClick={() => onSubmit(nameEditable ? draft.trim() : "")}>{zhCN.files.tarConfirm}</Button>
    </footer>
  </Dialog>;
}
