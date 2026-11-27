import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface BackUpButtonProps {
  onBack: () => void;
}

/** R59-C "返回上一级": a 32x32 round glass button at the start of the Files title row, left of the folder title. */
export function BackUpButton({ onBack }: BackUpButtonProps) {
  return (
    <button
      type="button"
      className="mp-files-back-btn mp-press"
      aria-label={zhCN.files.backToParent}
      title={zhCN.files.backToParent}
      onClick={onBack}
    >
      <Icon name="chevron-left" size={18} />
    </button>
  );
}
