import { Button } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import type { CloudTarget } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.clipboard;

export interface ClipboardTargetRowProps {
  target: CloudTarget;
  canChoose: boolean;
  onChoose: () => void;
}

/** CLIP-3c: shared destination row for the magnet dialog and the popup window. */
export function ClipboardTargetRow({ target, canChoose, onChoose }: ClipboardTargetRowProps) {
  return (
    <div className="mp-clipboard-target">
      <span className="mp-clipboard-target-label">{labels.targetFolder}</span>
      <Truncate text={target.name} className="mp-clipboard-target-name" />
      {canChoose ? (
        <Button variant="ghost" size="sm" className="mp-clipboard-target-pick"
          onClick={onChoose}>
          {labels.chooseFolder}
        </Button>
      ) : null}
    </div>
  );
}
