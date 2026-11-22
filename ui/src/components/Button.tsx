import type { ButtonHTMLAttributes, PointerEvent, ReactNode } from "react";

export type ButtonVariant = "primary" | "secondary" | "glass" | "ghost";
export type ButtonSize = "regular" | "md" | "sm";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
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
  className = "",
  type = "button",
  onPointerMove,
  children,
  ...rest
}: ButtonProps) {
  const usesSpecular = variant === "glass" || variant === "secondary";
  const usesPressScale = variant !== "primary";

  const handlePointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    if (usesSpecular) {
      const rect = event.currentTarget.getBoundingClientRect();
      event.currentTarget.style.setProperty("--mx", `${event.clientX - rect.left}px`);
      event.currentTarget.style.setProperty("--my", `${event.clientY - rect.top}px`);
    }
    onPointerMove?.(event);
  };

  const sizeClass = size === "regular" ? "" : `mp-btn--${size}`;
  const classes = [
    "mp-btn",
    `mp-btn--${variant}`,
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
      onPointerMove={handlePointerMove}
      {...rest}
    >
      {children}
    </button>
  );
}
