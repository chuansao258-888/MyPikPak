export type DriveCategory = "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";

export interface DriveEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveCategory;
  sizeBytes: number | null;
  modifiedAt: string | null;
}

export interface DrivePortError {
  code: string;
  messageKey: string;
  retry: "none" | "manual" | "reconcile";
  operationId?: string;
}
