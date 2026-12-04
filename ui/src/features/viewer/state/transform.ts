import type { ImageTransformState } from "./types";

export const IMAGE_SCALE_MIN = 0.1;
export const IMAGE_SCALE_MAX = 8;
export const IMAGE_BUTTON_ZOOM_FACTOR = 1.25;
export const IMAGE_WHEEL_ZOOM_FACTOR = 1.1;
export const IMAGE_PAN_CLAMP_VISIBLE_PX = 80;

export interface TransformDimensions {
  viewportWidth: number;
  viewportHeight: number;
  imageWidth: number;
  imageHeight: number;
}

export type ImageTransformAction =
  | ({ type: "zoom_in" } & Partial<TransformDimensions>)
  | ({ type: "zoom_out" } & Partial<TransformDimensions>)
  | ({
      type: "wheel_zoom";
      deltaY: number;
      pointerX?: number;
      pointerY?: number;
    } & Partial<TransformDimensions>)
  | { type: "set_fit" }
  | { type: "set_actual_size" }
  | ({ type: "rotate_cw" } & Partial<TransformDimensions>)
  | ({
      type: "pan_by";
      dx: number;
      dy: number;
    } & TransformDimensions)
  | ({ type: "reclamp" } & TransformDimensions)
  | { type: "reset" };

export function createInitialImageTransform(): ImageTransformState {
  return {
    scale: 1,
    fitMode: "fit",
    rotation: 0,
    panX: 0,
    panY: 0,
  };
}

export function clampScale(scale: number): number {
  if (!Number.isFinite(scale)) return 1;
  return Math.min(IMAGE_SCALE_MAX, Math.max(IMAGE_SCALE_MIN, Math.round(scale * 1000) / 1000));
}

export function computeFitScale(
  viewportWidth: number,
  viewportHeight: number,
  imageWidth: number,
  imageHeight: number,
  rotation: 0 | 90 | 180 | 270,
): number {
  if (viewportWidth <= 0 || viewportHeight <= 0 || imageWidth <= 0 || imageHeight <= 0) {
    return 1;
  }
  const swapped = rotation === 90 || rotation === 270;
  const rw = swapped ? imageHeight : imageWidth;
  const rh = swapped ? imageWidth : imageHeight;
  return Math.min(viewportWidth / rw, viewportHeight / rh, 1);
}

export function getEffectiveScale(
  state: ImageTransformState,
  dims?: Partial<TransformDimensions>,
): number {
  if (state.fitMode === "fit" && dims?.viewportWidth && dims?.viewportHeight && dims?.imageWidth && dims?.imageHeight) {
    return computeFitScale(
      dims.viewportWidth,
      dims.viewportHeight,
      dims.imageWidth,
      dims.imageHeight,
      state.rotation,
    );
  }
  return state.scale;
}

export function clampPan(
  pan: number,
  viewportSpan: number,
  renderedImageSpan: number,
  minVisiblePx = IMAGE_PAN_CLAMP_VISIBLE_PX,
): number {
  if (viewportSpan <= 0 || renderedImageSpan <= 0) {
    return 0;
  }
  const requiredVisible = Math.min(minVisiblePx, renderedImageSpan);
  const maxOffset = Math.max(0, (viewportSpan + renderedImageSpan) / 2 - requiredVisible);
  return Math.max(-maxOffset, Math.min(maxOffset, pan));
}

function rotatedDimensions(
  imageWidth: number,
  imageHeight: number,
  rotation: 0 | 90 | 180 | 270,
  scale: number,
): { width: number; height: number } {
  const swapped = rotation === 90 || rotation === 270;
  return {
    width: (swapped ? imageHeight : imageWidth) * scale,
    height: (swapped ? imageWidth : imageHeight) * scale,
  };
}

function clampPanState(
  panX: number,
  panY: number,
  scale: number,
  rotation: 0 | 90 | 180 | 270,
  dims?: Partial<TransformDimensions>,
): { panX: number; panY: number } {
  if (!dims?.viewportWidth || !dims?.viewportHeight || !dims?.imageWidth || !dims?.imageHeight) {
    return { panX, panY };
  }
  const rendered = rotatedDimensions(dims.imageWidth, dims.imageHeight, rotation, scale);
  return {
    panX: clampPan(panX, dims.viewportWidth, rendered.width),
    panY: clampPan(panY, dims.viewportHeight, rendered.height),
  };
}

export function imageTransformReducer(
  state: ImageTransformState,
  action: ImageTransformAction,
): ImageTransformState {
  switch (action.type) {
    case "reset":
      return createInitialImageTransform();
    case "set_fit":
      return {
        ...state,
        scale: 1,
        fitMode: "fit",
        panX: 0,
        panY: 0,
      };
    case "set_actual_size":
      return {
        ...state,
        scale: 1,
        fitMode: "custom",
        panX: 0,
        panY: 0,
      };
    case "zoom_in": {
      const baseScale = getEffectiveScale(state, action);
      const nextScale = clampScale(baseScale * IMAGE_BUTTON_ZOOM_FACTOR);
      const clamped = clampPanState(state.panX, state.panY, nextScale, state.rotation, action);
      return { ...state, scale: nextScale, fitMode: "custom", ...clamped };
    }
    case "zoom_out": {
      const baseScale = getEffectiveScale(state, action);
      const nextScale = clampScale(baseScale / IMAGE_BUTTON_ZOOM_FACTOR);
      const clamped = clampPanState(state.panX, state.panY, nextScale, state.rotation, action);
      return { ...state, scale: nextScale, fitMode: "custom", ...clamped };
    }
    case "wheel_zoom": {
      if (action.deltaY === 0) return state;
      const baseScale = getEffectiveScale(state, action);
      const factor = action.deltaY < 0 ? IMAGE_WHEEL_ZOOM_FACTOR : 1 / IMAGE_WHEEL_ZOOM_FACTOR;
      const nextScale = clampScale(baseScale * factor);
      let nextPanX = state.panX;
      let nextPanY = state.panY;
      if (
        action.viewportWidth &&
        action.viewportHeight &&
        action.pointerX !== undefined &&
        action.pointerY !== undefined &&
        baseScale > 0
      ) {
        const dxCenter = action.pointerX - action.viewportWidth / 2;
        const dyCenter = action.pointerY - action.viewportHeight / 2;
        const ratio = nextScale / baseScale;
        nextPanX = dxCenter - (dxCenter - state.panX) * ratio;
        nextPanY = dyCenter - (dyCenter - state.panY) * ratio;
      }
      const clamped = clampPanState(nextPanX, nextPanY, nextScale, state.rotation, action);
      return { ...state, scale: nextScale, fitMode: "custom", ...clamped };
    }
    case "rotate_cw": {
      const nextRotation = ((state.rotation + 90) % 360) as 0 | 90 | 180 | 270;
      const effective =
        state.fitMode === "fit" &&
        action.viewportWidth &&
        action.viewportHeight &&
        action.imageWidth &&
        action.imageHeight
          ? computeFitScale(
              action.viewportWidth,
              action.viewportHeight,
              action.imageWidth,
              action.imageHeight,
              nextRotation,
            )
          : state.scale;
      const clamped = clampPanState(state.panX, state.panY, effective, nextRotation, action);
      return { ...state, rotation: nextRotation, ...clamped };
    }
    case "pan_by": {
      const effective = getEffectiveScale(state, action);
      const clamped = clampPanState(
        state.panX + action.dx,
        state.panY + action.dy,
        effective,
        state.rotation,
        action,
      );
      return { ...state, ...clamped };
    }
    case "reclamp": {
      const effective = getEffectiveScale(state, action);
      const clamped = clampPanState(state.panX, state.panY, effective, state.rotation, action);
      return { ...state, ...clamped };
    }
  }
}

/** Fit a placeholder using original dimensions when available, otherwise its own aspect ratio. */
export function fitPlaceholder(stageWidth: number, stageHeight: number, original: { width: number; height: number } | null, thumbnail: { width: number; height: number } | null): { width: number; height: number } | null {
  const size = original && original.width > 0 && original.height > 0 ? original : thumbnail;
  if (!size || size.width <= 0 || size.height <= 0 || stageWidth <= 0 || stageHeight <= 0) return null;
  const scale = Math.min(stageWidth / size.width, stageHeight / size.height, ...(size === original ? [1] : []));
  return { width: size.width * scale, height: size.height * scale };
}
