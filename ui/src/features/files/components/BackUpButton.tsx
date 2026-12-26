import { BackButton } from "../../../components/BackButton";
import { zhCN } from "../../../locales/zh-CN";

export interface BackUpButtonProps {
  onBack: () => void;
  label?: string;
}

/** R59-C "返回上一级": a 32x32 round glass button at the start of the Files title row, left of the folder title. */
export function BackUpButton({ onBack, label = zhCN.files.backToParent }: BackUpButtonProps) {
  return <BackButton label={label} className="mp-files-back-btn" onClick={onBack} />;
}
