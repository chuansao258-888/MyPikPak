import type { KeepStrategy } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export const MIN_SIZE_OPTIONS: readonly { value: number; label: string }[] = [
  { value: 0, label: t.minSizeUnlimited },
  { value: 1_048_576, label: "1 MB" },
  { value: 10_485_760, label: "10 MB" },
  { value: 104_857_600, label: "100 MB" },
  { value: 1_073_741_824, label: "1 GB" },
];

export const STRATEGY_OPTIONS: readonly { value: KeepStrategy; label: string }[] = [
  { value: "oldest", label: t.strategyOldest },
  { value: "newest", label: t.strategyNewest },
  { value: "shortest-path", label: t.strategyShortestPath },
  { value: "preferred-folder", label: t.strategyPreferredFolder },
  { value: "clean-name", label: t.strategyCleanName },
];
