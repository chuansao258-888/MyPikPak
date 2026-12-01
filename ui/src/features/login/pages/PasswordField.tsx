import { useId, useState } from "react";
import { Button, Icon, Input } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export function PasswordField({
  label,
  value,
  onChange,
  placeholder,
  autoComplete = "off",
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  autoComplete?: string;
}) {
  const id = useId();
  const [visible, setVisible] = useState(false);
  return (
    <div className="mp-form-field">
      <label className="mp-form-field-label" htmlFor={id}>{label}</label>
      <div className="mp-login-pw">
        <Input
          id={id}
          type={visible ? "text" : "password"}
          value={value}
          placeholder={placeholder}
          autoComplete={autoComplete}
          onChange={(event) => onChange(event.currentTarget.value)}
        />
        <Button
          variant="ghost"
          size="sm"
          type="button"
          className="mp-login-pw-toggle"
          aria-label={visible ? zhCN.login.hidePassword : zhCN.login.showPassword}
          aria-pressed={visible}
          onClick={() => setVisible((v) => !v)}
        >
          <Icon name={visible ? "eye-off" : "eye"} size={18} />
        </Button>
      </div>
    </div>
  );
}
