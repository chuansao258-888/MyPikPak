import { Icon } from "./Icon";

/** Shared back control (LIB-B28): the round chevron-left icon button that the
 *  library, collections and work headers all use. */
export function BackButton({ label, onClick, className = "" }: { label: string; onClick: () => void; className?: string }) {
  return <button type="button" className={`mp-cinema-back ${className}`.trim()} aria-label={label} onClick={onClick}>
    <Icon name="chevron-left" size={16} />
  </button>;
}
