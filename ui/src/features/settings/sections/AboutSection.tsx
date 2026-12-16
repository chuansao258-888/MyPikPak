import { Button, InlineNotice, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DiagnosticsStatus, UpdateCheckResult } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface AboutSectionProps {
  appVersion: string;
  buildChannel: string;
  canCheckUpdate: boolean;
  checkingUpdate: boolean;
  updateResult: UpdateCheckResult | null;
  onCheckUpdate: () => void;
  canOpenLogs?: boolean;
  canToggleDebugLogging?: boolean;
  diagnosticsStatus?: DiagnosticsStatus | null;
  diagnosticsBusy?: boolean;
  diagnosticsError?: string | null;
  onOpenLogsDir?: () => void;
  onToggleDebugLogging?: (enabled: boolean) => void;
  canExportDiagnostics?: boolean;
  exportingDiagnostics?: boolean;
  exportFolderLabel?: string | null;
  exportError?: string | null;
  onExportDiagnostics?: () => void;
}

export function AboutSection({
  appVersion,
  buildChannel,
  canCheckUpdate,
  checkingUpdate,
  updateResult,
  onCheckUpdate,
  canOpenLogs = false,
  canToggleDebugLogging = false,
  diagnosticsStatus = null,
  diagnosticsBusy = false,
  diagnosticsError = null,
  onOpenLogsDir,
  onToggleDebugLogging,
  canExportDiagnostics = false,
  exportingDiagnostics = false,
  exportFolderLabel = null,
  exportError = null,
  onExportDiagnostics,
}: AboutSectionProps) {
  const t = zhCN.settings.about;
  const showButton = canCheckUpdate && updateResult?.status !== "unavailable";
  const showDiagnostics = canOpenLogs || canToggleDebugLogging || canExportDiagnostics;

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionVersion}</h3>
      <SettingRow
        title={t.appName}
        description={`${t.versionLabel}：${appVersion} · ${t.channelLabel}：${buildChannel}`}
        control={() =>
          showButton ? (
            <Button variant="secondary" size="sm" disabled={checkingUpdate} onClick={onCheckUpdate}>
              {checkingUpdate ? t.checkingUpdate : t.checkUpdate}
            </Button>
          ) : null
        }
      />
      {updateResult && updateResult.status !== "unavailable" ? (
        <div className="mp-settings-top-notice">
          <InlineNotice
            tone={updateResult.status === "error" ? "error" : "info"}
            message={
              updateResult.status === "up_to_date"
                ? t.upToDate(updateResult.currentVersion)
                : updateResult.status === "update_available"
                  ? t.updateAvailable(updateResult.latestVersion)
                  : t.updateError
            }
          />
        </div>
      ) : null}

      {showDiagnostics ? (
        <>
          <h3 className="mp-settings-group-title">{t.sectionDiagnostics}</h3>
          {canOpenLogs ? (
            <SettingRow
              title={t.openLogsTitle}
              description={t.openLogsDesc}
              control={() => (
                <Button variant="secondary" size="sm" onClick={onOpenLogsDir}>
                  {t.openLogsButton}
                </Button>
              )}
            />
          ) : null}
          {canExportDiagnostics ? (
            <SettingRow
              title={t.exportTitle}
              description={t.exportDesc}
              feedback={
                exportError
                  ? { kind: "error", message: exportError }
                  : exportFolderLabel
                    ? { kind: "saved", message: t.exportSuccess(exportFolderLabel) }
                    : undefined
              }
              control={() => (
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={exportingDiagnostics}
                  onClick={onExportDiagnostics}
                >
                  {exportingDiagnostics ? t.exportingButton : t.exportButton}
                </Button>
              )}
            />
          ) : null}
          {canToggleDebugLogging ? (
            <SettingRow
              title={t.debugLoggingTitle}
              description={t.debugLoggingDesc}
              control={(labelId) => (
                <Toggle
                  labelledBy={labelId}
                  checked={Boolean(diagnosticsStatus?.debugEnabled)}
                  busy={diagnosticsBusy}
                  onChange={(next) => onToggleDebugLogging?.(next)}
                />
              )}
            />
          ) : null}
          {diagnosticsError ? (
            <div className="mp-settings-top-notice">
              <InlineNotice tone="error" message={diagnosticsError} />
            </div>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
