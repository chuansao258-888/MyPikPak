import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface BackUpButtonProps {
  onBack: () => void;
  label?: string;
}

/** R59-C "返回上一级": a 32x32 round glass button at the start of the Files title row, left of the folder title. */
export function BackUpButton({ onBack, label = zhCN.files.backToParent }: BackUpButtonProps) {
  return (
    <button
      type="button"
      className="mp-files-back-btn mp-press"
      aria-label={label}
      title={label}
      onClick={onBack}
    >
      <Icon name="chevron-left" size={18} />
    </button>
  );
}
