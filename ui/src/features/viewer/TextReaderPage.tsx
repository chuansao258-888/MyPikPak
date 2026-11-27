import { useEffect, useMemo, useState } from "react";
import { zhCN } from "../../locales/zh-CN";
import { ViewerWindowTopBar } from "./components/ViewerWindowTopBar";
import { isMonospaceTextFile, prettyPrintJson } from "./state/text";
import type { OpenedPlayback, PlaybackPort } from "./state/types";

export interface TextReaderPageProps {
  port: PlaybackPort;
  opened: OpenedPlayback;
  sessionId: string;
  onClose: () => void;
}

export function TextReaderPage({ port, opened, sessionId, onClose }: TextReaderPageProps) {
  const [content, setContent] = useState<{ text: string; truncated: boolean; encoding: string }>();
  const [failed, setFailed] = useState(false);
  const [wrap, setWrap] = useState(true);
  const [pretty, setPretty] = useState(false);
  const name = opened.name ?? opened.film.items[opened.film.currentIndex]?.name ?? "";
  const isJson = name.toLowerCase().endsWith(".json");
  const monospace = isMonospaceTextFile(name);

  useEffect(() => {
    let cancelled = false;
    setFailed(false);
    void port.readText?.({
      key: { playbackId: opened.playbackId, windowId: opened.windowId, generation: opened.generation },
      expectedSessionId: sessionId,
    }).then((result) => {
      if (!cancelled) setContent(result);
    }, () => {
      if (!cancelled) setFailed(true);
    });
    return () => { cancelled = true; };
  }, [opened.generation, opened.playbackId, opened.windowId, port, sessionId]);

  const display = useMemo(() => {
    if (!content || !pretty || !isJson) return content?.text ?? "";
    return prettyPrintJson(content.text).text;
  }, [content, isJson, pretty]);

  return (
    <main className="mp-viewer-root mp-text-reader-root" aria-label={zhCN.viewer.textReaderLabel}>
      <ViewerWindowTopBar
        title={name}
        onClose={onClose}
        onMinimize={() => void port.minimizeWindow?.().catch(() => undefined)}
        onToggleMaximize={() => void port.toggleMaximizeWindow?.().catch(() => undefined)}
      />
      <div className="mp-text-reader-toolbar" role="toolbar" aria-label={zhCN.viewer.textToolbarLabel}>
        <button type="button" aria-pressed={wrap} onClick={() => setWrap((value) => !value)}>
          {zhCN.viewer.wrapText}
        </button>
        {isJson ? (
          <button type="button" aria-pressed={pretty} onClick={() => setPretty((value) => !value)}>
            {zhCN.viewer.prettyJson}
          </button>
        ) : null}
        <button type="button" disabled={!content}
          onClick={() => void navigator.clipboard?.writeText(display)}>{zhCN.viewer.copyText}</button>
        {content ? <span className="mp-text-reader-encoding">{content.encoding}</span> : null}
        {content?.truncated ? <span className="mp-text-reader-truncated" role="status">仅显示前 2 MB</span> : null}
      </div>
      <section className="mp-text-reader-stage">
        {failed ? <p role="alert">{zhCN.viewer.textLoadFailed}</p> : null}
        {!failed && !content ? <p>{zhCN.viewer.textLoading}</p> : null}
        {content ? (
          <pre className={`${wrap ? "mp-text-reader-content--wrap" : ""}${monospace ? " mp-text-reader-content--mono" : ""}`}>
            {display}
          </pre>
        ) : null}
      </section>
    </main>
  );
}
