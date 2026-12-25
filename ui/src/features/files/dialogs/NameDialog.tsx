import { useEffect, useState } from "react";
import { Button, Dialog, FormField } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { validateEntryName } from "../names";

export interface NameDialogProps {
  open: boolean;
  busy?: boolean;
  mode: "create" | "rename";
  initialValue?: string;
  /** Inline error text from the live check or the last submit (e.g. name_conflict). */
  errorText?: string | null;
  /** Suggested name to fill on demand; filling never auto-submits (UI-NAME-CONFLICT). */
  suggestion?: string | null;
  /** NAM-3/NAM-4: the check blocks submit only while the refusal is certain. */
  blocked?: boolean;
  /** Reports each user-edited draft for the debounced name check. */
  onDraftChange?: (draft: string) => void;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  onClose: () => void;
  onSubmit: (name: string) => void;
}

/**
 * Shared 新建文件夹 / 重命名 dialog (Figma 88 / 237): Dialog + FormField with
 * client-side validation mirroring the Rust rules, inline conflict error and a
 * "改用建议名称" fill-only suggestion.
 */
export function NameDialog({
  open,
  mode,
  busy = false,
  initialValue = "",
  errorText = null,
  suggestion = null,
  blocked = false,
  onDraftChange,
  originElement,
  onClose,
  onSubmit,
}: NameDialogProps) {
  const [draft, setDraft] = useState(initialValue);
  // U-1 (HIG entering-data): validate as people type, not before they have typed anything.
  const [touched, setTouched] = useState(false);

  useEffect(() => {
    if (open) {
      setDraft(initialValue);
      setTouched(false);
    }
  }, [open, initialValue]);

  const isCreate = mode === "create";
  const validationError = validateEntryName(draft);
  const unchanged = !isCreate && draft === initialValue;
  const submitDisabled = busy || validationError !== null || unchanged || blocked;
  const applyDraft = (value: string) => {
    setDraft(value);
    setTouched(true);
    onDraftChange?.(value);
  };

  return (
    <Dialog open={open} labelledBy="name-dialog-title" className={isCreate ? "mp-name-dialog-create" : "mp-name-dialog-rename"} onClose={onClose} pending={busy} dirty={draft !== initialValue} closeDisabled={busy} originElement={originElement}>
      <header className="mp-dialog-header">
        <h2 id="name-dialog-title">{isCreate ? zhCN.files.newFolderDialogTitle : zhCN.files.renameDialogTitle}</h2>
      </header>
      <div className="mp-dialog-body">
        <FormField
          label={isCreate ? zhCN.files.folderNameLabel : zhCN.files.newNameLabel}
          value={draft}
          onChange={applyDraft}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            if (!submitDisabled) onSubmit(draft.trim());
          }}
          autoFocus
          error={errorText ?? (touched ? validationError : null)}
          suggestion={
            suggestion
              ? { label: zhCN.files.useSuggestedName(suggestion), onClick: () => applyDraft(suggestion) }
              : null
          }
        />
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel disabled={busy}>{zhCN.files.cancelLabel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={submitDisabled} onClick={() => onSubmit(draft.trim())}>
          {isCreate ? zhCN.files.createLabel : zhCN.files.rename}
        </Button>
      </footer>
    </Dialog>
  );
}
