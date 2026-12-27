import { useEffect, useRef, useState } from "react";
import { Button } from "../../../components";
import type { LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { SettingRow } from "./SettingRow";

export type SiteVerificationPort = Pick<LibraryPort, "siteState" | "siteForget">;

export function SiteVerificationRow({ port, sessionId }: { port: SiteVerificationPort; sessionId: string }) {
  const text = zhCN.settings.siteVerification;
  const [known, setKnown] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const live = useRef(true);
  const currentSession = useRef(sessionId);
  currentSession.current = sessionId;

  useEffect(() => {
    live.current = true;
    let current = true;
    setKnown(false);
    setError(null);
    void port.siteState({ expectedSessionId: sessionId }).then((state) => {
      if (current && live.current && currentSession.current === sessionId) setKnown(state.known);
    }).catch(() => undefined);
    return () => {
      current = false;
      live.current = false;
    };
  }, [port, sessionId]);

  if (!known) return null;

  const forget = async () => {
    const expectedSessionId = sessionId;
    setKnown(false);
    setError(null);
    setPending(true);
    try {
      await port.siteForget({ expectedSessionId });
    } catch {
      if (live.current && currentSession.current === expectedSessionId) {
        setKnown(true);
        setError(text.clearFailed);
      }
    } finally {
      if (live.current) setPending(false);
    }
  };

  return <SettingRow
    title={text.title}
    description={text.description}
    feedback={error ? { kind: "error", message: error } : undefined}
    control={() => <Button variant="secondary" size="sm" pending={pending} onClick={() => void forget()}>{text.clear}</Button>}
  />;
}
