export type SharedDriveCategory = "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";
export interface SharedDriveEntry {
  id: string; name: string; kind: "folder" | "file"; category: SharedDriveCategory;
  sizeBytes: number | null; modifiedAt: string | null; starred: boolean;
  previewChildren?: { id: string; category: SharedDriveCategory; modifiedAt?: string | null }[];
}
