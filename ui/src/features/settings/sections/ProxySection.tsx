import { useEffect, useId, useRef, useState } from "react";
import { Button, InlineNotice, Input, Radio } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, ProxyMode, ProxyPreference, SettingsValues } from "../state/types";

export interface ProxySectionProps {
  values: SettingsValues;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onTestAndSave: (draft: ProxyPreference, password: string) => Promise<boolean>;
}

export function ProxySection({
  values,
  savingKeys,
  feedback,
  onTestAndSave,
}: ProxySectionProps) {
  const t = zhCN.settings.proxy;
  const committed = values["network.proxy"];
  const [mode, setMode] = useState<ProxyMode>(committed.mode);
  const [host, setHost] = useState(committed.host ?? "");
  const [portText, setPortText] = useState(committed.port ? String(committed.port) : "");
  const [username, setUsername] = useState(committed.username ?? "");
  const [clearPassword, setClearPassword] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);
  const passwordInputRef = useRef<HTMLInputElement>(null);
  const radioName = useId();
  const hostId = useId();
  const portId = useId();
  const userId = useId();
  const passId = useId();

  useEffect(() => {
    setMode(committed.mode);
    setHost(committed.host ?? "");
    setPortText(committed.port ? String(committed.port) : "");
    setUsername(committed.username ?? "");
    setClearPassword(false);
    setValidationError(null);
    if (passwordInputRef.current) {
      passwordInputRef.current.value = "";
    }
  }, [committed]);

  const busy = Boolean(savingKeys["network.proxy"]);
  const proxyFeedback = feedback["network.proxy"];
  const needsServer = mode === "http" || mode === "socks5";

  const handleSubmit = async () => {
    if (busy) return;
    setValidationError(null);
    let parsedPort: number | undefined;
    if (needsServer) {
      const trimmedHost = host.trim();
      const portNum = Number(portText.trim());
      if (!trimmedHost || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
        setValidationError(t.invalidHostPort);
        return;
      }
      parsedPort = portNum;
    }
    const rawPassword = passwordInputRef.current?.value ?? "";
    if (passwordInputRef.current) {
      passwordInputRef.current.value = "";
    }
    const draft: ProxyPreference = needsServer
      ? {
          mode,
          host: host.trim(),
          port: parsedPort,
          username: username.trim() || undefined,
          hasPassword: committed.hasPassword,
          ...(clearPassword && !rawPassword ? { clearPassword: true } : {}),
        }
      : { mode };
    await onTestAndSave(draft, rawPassword);
  };

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionMode}</h3>
      <div className="mp-radio-group" role="radiogroup" aria-label={t.sectionMode}>
        <Radio
          name={radioName}
          label={t.modeSystem}
          description={t.modeSystemDesc}
          checked={mode === "system"}
          disabled={busy}
          onChange={() => setMode("system")}
        />
        <Radio
          name={radioName}
          label={t.modeNone}
          description={t.modeNoneDesc}
          checked={mode === "none"}
          disabled={busy}
          onChange={() => setMode("none")}
        />
        <Radio
          name={radioName}
          label={t.modeHttp}
          description={t.modeHttpDesc}
          checked={mode === "http"}
          disabled={busy}
          onChange={() => setMode("http")}
        />
        <Radio
          name={radioName}
          label={t.modeSocks5}
          description={t.modeSocks5Desc}
          checked={mode === "socks5"}
          disabled={busy}
          onChange={() => setMode("socks5")}
        />
      </div>

      {needsServer ? (
        <>
          <h3 className="mp-settings-group-title">{t.sectionServer}</h3>
          <div className="mp-proxy-grid">
            <div className="mp-form-field">
              <label className="mp-form-field-label" htmlFor={hostId}>{t.hostLabel}</label>
              <Input
                id={hostId}
                value={host}
                disabled={busy}
                onChange={(e) => setHost(e.currentTarget.value)}
              />
            </div>
            <div className="mp-form-field">
              <label className="mp-form-field-label" htmlFor={portId}>{t.portLabel}</label>
              <Input
                id={portId}
                inputMode="numeric"
                value={portText}
                disabled={busy}
                onChange={(e) => setPortText(e.currentTarget.value)}
              />
            </div>
            <div className="mp-form-field">
              <label className="mp-form-field-label" htmlFor={userId}>{t.usernameLabel}</label>
              <Input
                id={userId}
                value={username}
                disabled={busy}
                onChange={(e) => setUsername(e.currentTarget.value)}
              />
            </div>
            <div className="mp-form-field">
              <label className="mp-form-field-label" htmlFor={passId}>{t.passwordLabel}</label>
              <Input
                id={passId}
                ref={passwordInputRef}
                type="password"
                defaultValue=""
                placeholder={committed.hasPassword ? t.passwordSavedHint : t.passwordPlaceholder}
                disabled={busy || clearPassword}
                autoComplete="off"
              />
              {committed.hasPassword ? (
                <label className="mp-proxy-clear-pw">
                  <input
                    type="checkbox"
                    checked={clearPassword}
                    disabled={busy}
                    onChange={(e) => setClearPassword(e.currentTarget.checked)}
                  />
                  <span>{t.clearSavedPassword}</span>
                </label>
              ) : null}
            </div>
          </div>
        </>
      ) : null}

      {needsServer && username.trim() ? <p role="note">{t.authenticatedWebViewNote}</p> : null}
      <p role="note">{t.videoNote}</p>

      {validationError ? (
        <div className="mp-settings-top-notice">
          <InlineNotice tone="error" message={validationError} />
        </div>
      ) : null}
      {proxyFeedback && proxyFeedback.kind !== "saved" ? (
        <div className="mp-settings-top-notice">
          <InlineNotice tone="error" message={proxyFeedback.message} />
        </div>
      ) : null}

      <div className="mp-proxy-actions">
        <Button variant="primary" pending={busy} onClick={() => void handleSubmit()}>
          {/* PX-UX-01: none/system save without a network test (PX-PR-13). */}
          {busy ? (needsServer ? t.testing : zhCN.settings.saving) : needsServer ? t.testAndSave : t.save}
        </Button>
        {proxyFeedback?.kind === "saved" ? (
          <span className="mp-setting-status mp-setting-status--saved" role="status">{proxyFeedback.message} {t.restartProxyNote}</span>
        ) : null}
      </div>
    </div>
  );
}
