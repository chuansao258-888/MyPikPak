import { Component, createRef, Fragment, type ErrorInfo, type ReactNode } from "react";
import { Button, EmptyState, NoticeCard } from "../../components";
import { logUiDiagnostic } from "../../ipc/diagnostics";
import { zhCN } from "../../locales/zh-CN";
import { StandInPageMenu } from "./pageShells";

interface Props {
  /** R-LIB1: one section/page wrapper; a render throw here must not blank the app. */
  children: ReactNode;
  /** Stays above the error, so a page that shares its place with others does not lock them out. */
  header?: ReactNode;
}

interface State {
  error: Error | null;
  epoch: number;
}

/** R-LIB1: workspace content-root boundary. A single page failing to render shows
 *  an in-page error with 重试 instead of leaving a white window. */
export class ContentErrorBoundary extends Component<Props, State> {
  state: State = { error: null, epoch: 0 };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  componentDidCatch(error: unknown, info: ErrorInfo): void {
    logUiDiagnostic(
      "error",
      "workspace.section",
      `${error instanceof Error ? error.stack ?? error.message : String(error)} | ${info.componentStack ?? ""}`,
    );
  }

  private readonly page = createRef<HTMLDivElement>();

  private readonly retry = () => {
    this.setState((state) => ({ error: null, epoch: state.epoch + 1 }));
  };

  render() {
    if (this.state.error) {
      return <>{this.props.header}<div ref={this.page} className="mp-content-error" style={{ display: "flex", flex: "1 1 auto", minHeight: 0, flexDirection: "column", justifyContent: "center" }}>
        <NoticeCard
          tone="error"
          message={(
            <EmptyState
              icon="alert"
              title={zhCN.common.pageError.title}
              description={zhCN.common.pageError.description}
              action={<Button variant="secondary" onClick={this.retry}>{zhCN.common.pageError.retry}</Button>}
            />
          )}
        />
        <StandInPageMenu page={this.page} onRefresh={this.retry} />
      </div></>;
    }
    return <Fragment key={this.state.epoch}>{this.props.children}</Fragment>;
  }
}
