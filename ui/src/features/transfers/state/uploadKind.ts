export type UploadKind = "folders" | "files";

export function effectiveUploadKind(
  kind: UploadKind | null,
  folders: number,
  files: number,
): UploadKind | null {
  return folders === 0 || files === 0 ? null : kind;
}
