export type Tab = "cloud" | "upload" | "completed";
export type FailedKind = "cloud" | "upload" | "download";

export const TAB_ORDER: readonly Tab[] = ["cloud", "upload", "completed"];
export const PANEL_WIDTH = 340;
export const PANEL_HEIGHT = 266.4;
export const BALL = 56;
export const MARGIN = 8;
export const DRAG_THRESHOLD = 5;
export const LEAVE_DELAY = 120;

export interface Insets {
  right: number;
  bottom: number;
}
