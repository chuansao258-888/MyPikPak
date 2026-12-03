import type { ComponentPropsWithoutRef } from "react";
import { Icon } from "./Icon";

interface MediaStepButtonProps extends Omit<ComponentPropsWithoutRef<"button">, "children" | "type"> {
  direction: "prev" | "next";
}

/** UI-R65: the shared stage-edge previous/next button for the image viewer and the video player. */
export function MediaStepButton({ direction, className, ...props }: MediaStepButtonProps) {
  return (
    <button
      type="button"
      className={`mp-viewer-side-nav mp-viewer-side-nav--${direction}${className ? ` ${className}` : ""}`}
      {...props}
    >
      <Icon name={direction === "prev" ? "chevron-left" : "chevron-right"} size={20} />
    </button>
  );
}
