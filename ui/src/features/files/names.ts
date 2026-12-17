import { zhCN } from "../../locales/zh-CN";

/**
 * Client-side name validation mirroring the Rust entry validation (core write.rs)
 * so the primary button can be disabled before any provider call. The Rust layer
 * re-validates authoritatively.
 */
export function validateEntryName(name: string): string | null {
  if (name.trim().length === 0) {
    return zhCN.files.nameEmpty;
  }
  if (name === "." || name === "..") {
    return zhCN.files.nameDotReserved;
  }
  if (name.split("").some((char) => {
    const code = char.charCodeAt(0);
    return code < 0x20 || code === 0x7f || char === "/" || char === "\\";
  })) {
    return zhCN.files.nameInvalidChars;
  }
  return null;
}
