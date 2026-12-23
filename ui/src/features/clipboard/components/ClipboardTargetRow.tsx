import type { ReactNode } from "react";
import { Button } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import type { CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.clipboard;

export interface ClipboardTargetRowProps {
  target: CloudTarget;
  canChoose: boolean;
  onChoose: () => void;
  /** LNK-3: the popup/in-page card uses the plain inline row; the summary keeps the old boxed row. */
  variant?: "boxed" | "plain";
  /** LNK-3: in-page card keeps 高级添加 at the end of the folder row. */
  extra?: ReactNode;
}

/** CLIP-3c: shared destination row for the magnet dialog and the popup window. */
export function ClipboardTargetRow({
  target,
  canChoose,
  onChoose,
  variant = "boxed",
  extra,
}: ClipboardTargetRowProps) {
  return (
    <div className={`mp-clipboard-target${variant === "plain" ? " mp-clipboard-target--plain" : ""}`}>
      <span className="mp-clipboard-target-label">{labels.targetFolder}</span>
      <Truncate text={target.name} className="mp-clipboard-target-name" />
      {canChoose ? (
        <Button variant="ghost" size="sm" className="mp-clipboard-target-pick"
          onClick={onChoose}>
          {labels.chooseFolder}
        </Button>
      ) : null}
      {extra}
    </div>
  );
}
