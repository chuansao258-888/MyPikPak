import { useEffect, useMemo, useState } from "react";
import { Button, InlineNotice } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import { ViewerWindowTopBar } from "./components/ViewerWindowTopBar";
import { isMonospaceTextFile, prettyPrintJson } from "./state/text";
import type { OpenedPlayback, PlaybackPort } from "./state/types";

const TEXT_CHUNK_LINES = 200;

export function splitTextIntoChunks(text: string, linesPerChunk = TEXT_CHUNK_LINES): string[] {
  if (!text) return [""];
  const lines = text.split("\n");
  const chunks: string[] = [];
  for (let i = 0; i < lines.length; i += linesPerChunk) {
    chunks.push(lines.slice(i, i + linesPerChunk).join("\n"));
  }
  return chunks;
}

export interface TextReaderPageProps {
  port: PlaybackPort;
  opened: OpenedPlayback;
  sessionId: string;
  onClose: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
}

export function TextReaderPage({ port, opened, sessionId, onClose, onSessionChanged }: TextReaderPageProps) {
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
    }, (error: unknown) => {
      if (cancelled) return;
      const code = (error as { code?: string })?.code;
      if (code === "session_changed" || code === "stale_session") {
        onSessionChanged?.(error, sessionId);
        return;
      }
      setFailed(true);
    });
    return () => { cancelled = true; };
  }, [onSessionChanged, opened.generation, opened.playbackId, opened.windowId, port, sessionId]);

  const display = useMemo(() => {
    if (!content || !pretty || !isJson) return content?.text ?? "";
    return prettyPrintJson(content.text).text;
  }, [content, isJson, pretty]);

  const chunks = useMemo(() => (content ? splitTextIntoChunks(display) : []), [content, display]);
  const contentClass = `${wrap ? "mp-text-reader-content--wrap" : ""}${monospace ? " mp-text-reader-content--mono" : ""}`.trim();

  return (
    <main className="mp-viewer-root mp-text-reader-root" aria-label={zhCN.viewer.textReaderLabel}>
      <ViewerWindowTopBar
        title={name}
        onClose={onClose}
        onMinimize={() => void port.minimizeWindow?.().catch(() => undefined)}
        onToggleMaximize={() => void port.toggleMaximizeWindow?.().catch(() => undefined)}
      />
      <div className="mp-text-reader-toolbar" role="toolbar" aria-label={zhCN.viewer.textToolbarLabel}>
        <Button
          variant="secondary"
          appearance="overlay"
          size="sm"
          aria-pressed={wrap}
          onClick={() => setWrap((value) => !value)}
        >
          {zhCN.viewer.wrapText}
        </Button>
        {isJson ? (
          <Button
            variant="secondary"
            appearance="overlay"
            size="sm"
            aria-pressed={pretty}
            onClick={() => setPretty((value) => !value)}
          >
            {zhCN.viewer.prettyJson}
          </Button>
        ) : null}
        <Button
          variant="secondary"
          appearance="overlay"
          size="sm"
          disabled={!content}
          onClick={() => {
            navigator.clipboard?.writeText(display).catch(() => undefined);
          }}
        >
          {zhCN.viewer.copyText}
        </Button>
        {content ? <span className="mp-text-reader-encoding">{content.encoding}</span> : null}
        {content?.truncated ? <span className="mp-text-reader-truncated" role="status">{zhCN.viewer.textTruncatedNotice}</span> : null}
      </div>
      <section className="mp-text-reader-stage">
        {failed ? <InlineNotice tone="error" message={zhCN.viewer.textLoadFailed} /> : null}
        {!failed && !content ? <p>{zhCN.viewer.textLoading}</p> : null}
        {content
          ? chunks.map((chunk, idx) => (
              <pre
                key={idx}
                className={`mp-text-reader-chunk${contentClass ? ` ${contentClass}` : ""}`}
              >
                {chunk}
              </pre>
            ))
          : null}
      </section>
    </main>
  );
}
