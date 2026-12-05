import { zhCN } from "../../../locales/zh-CN";
import { formatByteSize } from "../../../domain/format";

export function formatBytes(bytes: number | null): string {
  return formatByteSize(bytes, "file", zhCN.unknownMeta);
}
