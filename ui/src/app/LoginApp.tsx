import { FeedbackProvider, FeedbackRegion } from "../components";
import { useReloadGuard } from "../components/shortcuts";
import { LoginWorkspace } from "./LoginWorkspace";
import { useSessionLifecycle } from "./hooks/useSessionLifecycle";
import type { AppProps } from "./types";
import { zhCN } from "../locales/zh-CN";

function noop() {
  return undefined;
}

/**
 * WIN-1a: the login window renders only the login surface. No workspace hook,
 * port or subscription is mounted here — only the session lifecycle, so the
 * login page keeps following logout/restore notices. The host keeps the
 * login→workspace handover (`startup_select`); this component adds no switch.
 */
export function LoginApp({
  sessionPort,
  sessionControl,
  windowLabel,
}: Pick<AppProps, "sessionPort" | "sessionControl" | "windowLabel">) {
  useReloadGuard();
  const sessionLife = useSessionLifecycle({
    sessionPort,
    sessionControl,
    windowLabel,
    onLoginSuccess: noop,
    onAuthenticatedSession: noop,
    onProjectionSessionChanged: noop,
    onBeforeLogout: noop,
  });
  return (
    <FeedbackProvider defaultRegion="login" dismissLabel={zhCN.common.close}>
      <FeedbackRegion id="login" />
      <LoginWorkspace
        sessionPort={sessionPort}
        sessionControl={sessionControl}
        sessionLife={sessionLife}
      />
    </FeedbackProvider>
  );
}
