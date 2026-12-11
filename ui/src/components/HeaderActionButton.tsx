import { Button, type ButtonProps } from "./Button";

/** TOP-PR-6 / DESIGN-PREF-44: the shared rectangular title-row action button
 *  (secondary, 36 px, pill radius); pages must not hand-roll their own. */
export function HeaderActionButton({ className = "", ...rest }: ButtonProps) {
  return <Button {...rest} variant="secondary" size="sm" className={`mp-header-action ${className}`.trim()} />;
}
