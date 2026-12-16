import type { ButtonHTMLAttributes, MouseEvent, ReactNode, Ref } from "react";
import { Spinner } from "./Spinner";
import { usePointerSpecular } from "./usePointerSpecular";

export type ButtonVariant = "primary" | "secondary" | "glass" | "ghost";
export type ButtonSize = "regular" | "md" | "sm";
export type ButtonTone = "default" | "danger";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  tone?: ButtonTone;
  /** R28: shows the shared spinner, marks `aria-busy`, and blocks duplicate submits. */
  pending?: boolean;
  ref?: Ref<HTMLButtonElement>;
  children: ReactNode;
}

/**
 * Shared Button primitive.
 * Glass and secondary variants receive CSS-only FX-02 pointer specular via --mx/--my
 * without triggering React re-renders.
 */
export function Button({
  variant = "secondary",
  size = "regular",
  tone = "default",
  pending = false,
  disabled,
  className = "",
  type = "button",
  onClick,
  onPointerMove,
  children,
  ...rest
}: ButtonProps) {
  const usesSpecular = variant === "glass" || variant === "secondary";
  const usesPressScale = variant !== "primary";
  const specularHandlers = usePointerSpecular<HTMLButtonElement>();
  const handleClick = (event: MouseEvent<HTMLButtonElement>) => {
    if (pending) {
      event.preventDefault();
      return;
    }
    onClick?.(event);
  };

  const sizeClass = size === "regular" ? "" : `mp-btn--${size}`;
  const classes = [
    "mp-btn",
    `mp-btn--${variant}`,
    tone === "danger" ? "mp-btn--danger-tone" : "",
    sizeClass,
    pending ? "mp-btn--pending" : "",
    usesSpecular ? "mp-lit" : "",
    usesPressScale ? "mp-press" : "",
    className,
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <button
      type={type}
      className={classes}
      disabled={disabled || pending}
      aria-busy={pending ? true : undefined}
      onPointerEnter={usesSpecular ? specularHandlers.onPointerEnter : undefined}
      onPointerMove={usesSpecular && specularHandlers.onPointerMove
        ? (event) => { specularHandlers.onPointerMove?.(event); onPointerMove?.(event); }
        : onPointerMove}
      onClick={handleClick}
      {...rest}
    >
      {pending ? <Spinner size="sm" aria-hidden="true" className="mp-btn-pending-icon" /> : null}
      {children}
    </button>
  );
}
