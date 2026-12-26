import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { PAGE_KEYS } from "./shortcuts";

/** Shared back control (LIB-B28, UI-78): the round glass button at the start of the
 *  title or path row of files, library, collections and duplicates. */
export function BackButton({ label, onClick, className = "" }: { label: string; onClick: () => void; className?: string }) {
  return <IconButton size="md" appearance="glass" label={label} shortcut={PAGE_KEYS.back} className={`mp-back-btn mp-press ${className}`.trim()} onClick={onClick}>
    <Icon name="chevron-left" size={18} />
  </IconButton>;
}
