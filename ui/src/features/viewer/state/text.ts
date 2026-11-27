import { fileExtension, isTextLikeFileName, TEXT_LIKE_EXTENSIONS } from "../../../domain/textFiles";

export { fileExtension, isTextLikeFileName, TEXT_LIKE_EXTENSIONS };

const MONOSPACE_EXTENSION_SET = new Set([
  "log", "json", "xml", "yaml", "yml", "ini", "nfo", "js", "ts", "py", "rs", "go",
  "java", "c", "cpp", "h", "sh", "ps1", "bat", "html", "css",
]);

export function isMonospaceTextFile(name: string): boolean {
  return MONOSPACE_EXTENSION_SET.has(fileExtension(name));
}

export function prettyPrintJson(text: string): { text: string; formatted: boolean } {
  try {
    return { text: JSON.stringify(JSON.parse(text), null, 2), formatted: true };
  } catch {
    return { text, formatted: false };
  }
}
