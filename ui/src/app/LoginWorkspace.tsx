import { Button, InlineNotice } from "../components";
import { LoginPage } from "../features/login";
import "./LoginWorkspace.css";
import { zhCN } from "../locales/zh-CN";
import type { useSessionLifecycle } from "./hooks/useSessionLifecycle";
import type { AppProps } from "./types";

export function LoginWorkspace({ sessionPort, sessionControl, sessionLife }: {
  sessionPort: AppProps["sessionPort"];
  sessionControl?: AppProps["sessionControl"];
  sessionLife: ReturnType<typeof useSessionLifecycle>;
}) {
  return <>
    <LoginPage
      key={`login:${sessionLife.loginNotice?.code ?? "clean"}`}
      sessionPort={sessionPort}
      initialNotice={sessionLife.loginNotice}
      signedOutReason={sessionLife.signedOutReason}
      onAuthenticated={sessionLife.handleAuthenticated}
    />
    {sessionControl && (sessionLife.logoutFailure || sessionLife.restoreFailed) ? (
      <div className="mp-login-session-dock">
        <InlineNotice
          tone="error"
          message={sessionLife.logoutFailure ? zhCN.logout.failure : zhCN.files.restoreSessionFailed}
          action={sessionLife.logoutFailure ? (
            <Button variant="secondary" disabled={sessionLife.retryingLogout}
              onClick={() => sessionLife.retryLogout(sessionLife.logoutFailure!.revision)}>
              {zhCN.logout.retryAction}
            </Button>
          ) : undefined}
        />
      </div>
    ) : null}
  </>;
}
