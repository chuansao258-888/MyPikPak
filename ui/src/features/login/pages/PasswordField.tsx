import { useId, useState } from "react";
import { FieldShell, Icon, IconButton, Input } from "../../../components";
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
      <FieldShell variant="form">
        <Input
          variant="embedded"
          className="mp-login-pw-input"
          id={id}
          type={visible ? "text" : "password"}
          value={value}
          placeholder={placeholder}
          autoComplete={autoComplete}
          onChange={(event) => onChange(event.currentTarget.value)}
        />
        <IconButton
          size="sm"
          label={visible ? zhCN.login.hidePassword : zhCN.login.showPassword}
          aria-pressed={visible}
          onClick={() => setVisible((v) => !v)}
        >
          <Icon name={visible ? "eye-off" : "eye"} size={18} />
        </IconButton>
      </FieldShell>
    </div>
  );
}
