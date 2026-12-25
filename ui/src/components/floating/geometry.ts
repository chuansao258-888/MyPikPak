export type FloatingSide = "top" | "bottom" | "left" | "right";
export type FloatingAlign = "start" | "end";
export type FloatingPlacement = `${FloatingSide}-${FloatingAlign}`;

export interface FloatingPoint {
  x: number;
  y: number;
}

export interface FloatingRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

/** An element or a virtual anchor (e.g. a submenu parent's horizontal span). */
export interface FloatingAnchor {
  getBoundingClientRect(): FloatingRect;
}

export function parsePlacement(placement: FloatingPlacement): { side: FloatingSide; align: FloatingAlign } {
  const [side, align] = placement.split("-") as [FloatingSide, FloatingAlign];
  return { side, align };
}

export function transformOriginFor(side: FloatingSide, align: FloatingAlign): string {
  if (side === "bottom") return `top ${align === "start" ? "left" : "right"}`;
  if (side === "top") return `bottom ${align === "start" ? "left" : "right"}`;
  if (side === "right") return `${align === "start" ? "top" : "bottom"} left`;
  return `${align === "start" ? "top" : "bottom"} right`;
}

export interface FloatingGeometryInput {
  anchorRect: FloatingRect;
  floatingSize: { width: number; height: number };
  placement: FloatingPlacement;
  offset: number;
  margin: number;
  matchWidth: boolean;
  minSpace?: number;
  bounds: FloatingRect;
  origin: { left: number; top: number; bottom?: number };
}

export interface FloatingGeometry {
  /** Viewport-space position, clamped to `bounds`. */
  viewportLeft: number;
  viewportTop: number;
  /** Style-space position relative to `origin`. */
  left: number;
  top: number;
  /** Bottom-anchor offset for top-side placement (keeps the layer glued to the anchor). */
  bottom: number;
  side: FloatingSide;
  align: FloatingAlign;
  transformOrigin: string;
  availableSpace: number;
  minWidth?: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, max));
}

export function computeFloatingGeometry(input: FloatingGeometryInput): FloatingGeometry {
  const { anchorRect, floatingSize, placement, offset, margin, matchWidth, minSpace, bounds, origin } = input;
  const preferred = parsePlacement(placement);
  const { side: preferredSide, align } = preferred;
  const width = floatingSize.width;
  const height = floatingSize.height;

  const spaceTop = anchorRect.top - offset - margin - bounds.top;
  const spaceBottom = bounds.bottom - margin - (anchorRect.bottom + offset);
  const spaceLeft = anchorRect.left - offset - margin - bounds.left;
  const spaceRight = bounds.right - margin - (anchorRect.right + offset);

  const vertical = preferredSide === "top" || preferredSide === "bottom";
  const preferredSpace = vertical
    ? (preferredSide === "bottom" ? spaceBottom : spaceTop)
    : (preferredSide === "right" ? spaceRight : spaceLeft);
  const oppositeSide: FloatingSide = preferredSide === "bottom" ? "top"
    : preferredSide === "top" ? "bottom"
    : preferredSide === "right" ? "left" : "right";
  const oppositeSpace = vertical
    ? (preferredSide === "bottom" ? spaceTop : spaceBottom)
    : (preferredSide === "right" ? spaceLeft : spaceRight);

  const required = minSpace !== undefined ? minSpace : (vertical ? height : width);
  const side = preferredSpace < required && oppositeSpace > preferredSpace ? oppositeSide : preferredSide;

  let left: number;
  let top: number;
  if (side === "bottom") {
    top = anchorRect.bottom + offset;
    left = align === "start" ? anchorRect.left : anchorRect.right - width;
  } else if (side === "top") {
    top = anchorRect.top - offset - height;
    left = align === "start" ? anchorRect.left : anchorRect.right - width;
  } else if (side === "right") {
    left = anchorRect.right + offset;
    top = align === "start" ? anchorRect.top : anchorRect.bottom - height;
  } else {
    left = anchorRect.left - offset - width;
    top = align === "start" ? anchorRect.top : anchorRect.bottom - height;
  }

  const horizontalExtent = matchWidth ? anchorRect.width : width;
  const minLeft = bounds.left + margin;
  const minTop = bounds.top + margin;
  const maxLeft = Math.max(minLeft, bounds.right - margin - horizontalExtent);
  const maxTop = Math.max(minTop, bounds.bottom - margin - height);
  const clampedLeft = clamp(left, minLeft, maxLeft);
  const clampedTop = clamp(top, minTop, maxTop);

  let availableSpace: number;
  if (side === "bottom") {
    availableSpace = bounds.bottom - margin - Math.max(bounds.top + margin, anchorRect.bottom + offset);
  } else if (side === "top") {
    availableSpace = anchorRect.top - offset - (bounds.top + margin);
  } else if (side === "right") {
    availableSpace = bounds.right - margin - Math.max(bounds.left + margin, anchorRect.right + offset);
  } else {
    availableSpace = anchorRect.left - offset - (bounds.left + margin);
  }

  return {
    viewportLeft: clampedLeft,
    viewportTop: clampedTop,
    left: clampedLeft - origin.left,
    top: clampedTop - origin.top,
    bottom: (origin.bottom ?? bounds.bottom) - (anchorRect.top - offset),
    side,
    align,
    transformOrigin: transformOriginFor(side, align),
    availableSpace,
    minWidth: matchWidth ? anchorRect.width : undefined,
  };
}

/** Horizontal span of `horizontal` (menu edge) and vertical span of `vertical` (trigger row). */
export function spanAnchor(
  horizontal: () => Element | null | undefined,
  vertical: () => Element | null | undefined,
): FloatingAnchor {
  return {
    getBoundingClientRect: () => {
      const h = horizontal()?.getBoundingClientRect();
      const v = vertical()?.getBoundingClientRect();
      const left = h?.left ?? 0;
      const right = h?.right ?? 0;
      const top = v?.top ?? 0;
      const bottom = v?.bottom ?? 0;
      return { left, right, top, bottom, width: right - left, height: bottom - top };
    },
  };
}
