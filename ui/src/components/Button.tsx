import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { usePointerSpecular } from "./usePointerSpecular";

export type ButtonVariant = "primary" | "secondary" | "glass" | "ghost";
export type ButtonSize = "regular" | "md" | "sm";
export type ButtonTone = "default" | "danger";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  tone?: ButtonTone;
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
  className = "",
  type = "button",
  onPointerMove,
  children,
  ...rest
}: ButtonProps) {
  const usesSpecular = variant === "glass" || variant === "secondary";
  const usesPressScale = variant !== "primary";
  const specularHandlers = usePointerSpecular<HTMLButtonElement>();

  const sizeClass = size === "regular" ? "" : `mp-btn--${size}`;
  const classes = [
    "mp-btn",
    `mp-btn--${variant}`,
    tone === "danger" ? "mp-btn--danger-tone" : "",
    sizeClass,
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
      onPointerEnter={usesSpecular ? specularHandlers.onPointerEnter : undefined}
      onPointerMove={usesSpecular && specularHandlers.onPointerMove
        ? (event) => { specularHandlers.onPointerMove?.(event); onPointerMove?.(event); }
        : onPointerMove}
      {...rest}
    >
      {children}
    </button>
  );
}
