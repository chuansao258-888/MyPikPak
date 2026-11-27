export const TEXT_LIKE_EXTENSIONS = [
  "txt", "md", "log", "json", "csv", "xml", "yaml", "yml", "ini", "srt", "ass", "vtt",
  "nfo", "js", "ts", "py", "rs", "go", "java", "c", "cpp", "h", "sh", "ps1", "bat",
  "html", "css",
] as const;

const TEXT_LIKE_EXTENSION_SET = new Set<string>(TEXT_LIKE_EXTENSIONS);

export function fileExtension(name: string): string {
  const index = name.lastIndexOf(".");
  return index >= 0 ? name.slice(index + 1).toLowerCase() : "";
}

export function isTextLikeFileName(name: string): boolean {
  return TEXT_LIKE_EXTENSION_SET.has(fileExtension(name));
}
