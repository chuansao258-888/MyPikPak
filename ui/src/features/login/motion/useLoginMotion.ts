import { useLayoutEffect, useRef, useState } from "react";
import { DURATION, EASE, INDICATOR_DURATION_MS, SPRING_INDICATOR_EASING, isReducedMotionActive, runInterruptibleAnimation } from "../../../components/motion";
import type { LoginState } from "../state/types";
import { zhCN } from "../../../locales/zh-CN";
import "./login-motion.css";


export function useLoginMotion(state: LoginState) {
  const cardRef = useRef<HTMLElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const topbarRef = useRef<HTMLElement>(null);
  const [entrance, setEntrance] = useState<"entering" | "idle">("entering");
  const [entranceEpoch, setEntranceEpoch] = useState(0);
  const contentAnimation = useRef<Animation | null>(null);
  const heightAnimation = useRef<Animation | null>(null);
  const exitAnimation = useRef<Animation | null>(null);
  const previousPhase = useRef(state.phase);
  const previousPage = useRef(state.page);
  const previousHeight = useRef<number | null>(null);
  const lastSubpage = useRef<Exclude<LoginState["page"], "main">>("phone");
  const lastShake = useRef(-1);

  useLayoutEffect(() => {
    // R14a: logout lands on the main login page; replay the entrance exactly on the
    // authenticated -> signed_out transition so steady signed_out projections do not
    // retrigger it.
    if (previousPhase.current === "authenticated" && state.phase === "signed_out") {
      setEntranceEpoch((epoch) => epoch + 1);
      setEntrance("entering");
    }
    previousPhase.current = state.phase;
  }, [state.phase]);

  useLayoutEffect(() => {
    const card = cardRef.current;
    if (!card || typeof card.animate !== "function") { setEntrance("idle"); return; }
    // The authenticated-phase exit fade fills forwards; it must not suppress the replay.
    exitAnimation.current?.cancel();
    const reduced = isReducedMotionActive();
    const animation = card.animate(reduced ? [{ opacity: 0 }, { opacity: 1 }] : [
      { opacity: 0, transform: "translateY(12px) scale(.98)" },
      { opacity: 1, transform: "translateY(0) scale(1)" },
    ], { duration: reduced ? DURATION.reduced : INDICATOR_DURATION_MS, easing: reduced ? EASE.reduced : SPRING_INDICATOR_EASING });
    const top = topbarRef.current?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: reduced ? DURATION.reduced : DURATION.fast, delay: reduced ? 0 : 60, fill: "backwards" });
    animation.finished.then(() => setEntrance("idle")).catch(() => undefined);
    return () => { animation.cancel(); top?.cancel(); };
  }, [entranceEpoch]);

  useLayoutEffect(() => {
    const card = cardRef.current;
    const content = contentRef.current;
    if (!card || !content) return;
    if (previousPage.current !== state.page) {
      const back = state.page === "main";
      const oldHeight = previousHeight.current;
      if (typeof card.animate === "function") {
        const reduced = isReducedMotionActive();
        heightAnimation.current?.cancel();
        const endHeight = card.getBoundingClientRect().height;
        if (!reduced && oldHeight !== null) {
          const animation = card.animate([{ height: `${oldHeight}px` }, { height: `${endHeight}px` }], { duration: DURATION.normal, easing: EASE.standard });
          heightAnimation.current = animation;
        }
        runInterruptibleAnimation(content, contentAnimation,
          [{ opacity: 0, transform: `translateX(${back ? -16 : 16}px)` }, { opacity: 1, transform: "translateX(0)" }],
          [{ opacity: 0 }, { opacity: 1 }], { duration: DURATION.normal, easing: EASE.standard });
      }
      if (state.page !== "main") {
        lastSubpage.current = state.page;
        const title = content.querySelector<HTMLElement>("h1");
        if (title) { title.tabIndex = -1; title.focus({ preventScroll: true }); }
      } else {
        const label = { phone: zhCN.login.quickPhone, email: zhCN.login.quickEmail, qr: zhCN.login.quickQr }[lastSubpage.current];
        Array.from(content.querySelectorAll<HTMLButtonElement>(".mp-login-quick-btn")).find(button => button.textContent === label)?.focus({ preventScroll: true });
      }
      previousPage.current = state.page;
    }
  }, [state.page]);

  useLayoutEffect(() => {
    if (cardRef.current) previousHeight.current = cardRef.current.getBoundingClientRect().height;
  });

  useLayoutEffect(() => {
    if (state.phase !== "failed" || state.method?.kind !== "password" || !["auth_denied", "invalid_account_or_password"].includes(state.error?.code ?? "") || lastShake.current === state.launchSeq) return;
    lastShake.current = state.launchSeq;
    if (isReducedMotionActive()) cardRef.current?.animate?.([{ opacity: .8 }, { opacity: 1 }], { duration: DURATION.reduced });
    else cardRef.current?.animate?.([0, -6, 6, -6, 6, -6, 6, 0].map(x => ({ transform: `translateX(${x}px)` })), { duration: DURATION.slow });
  }, [state.phase, state.method, state.error, state.launchSeq]);

  useLayoutEffect(() => {
    if (state.phase !== "authenticated") return;
    const reduced = isReducedMotionActive();
    exitAnimation.current = cardRef.current?.animate?.(reduced ? [{ opacity: 1 }, { opacity: 0 }] : [{ opacity: 1, transform: "scale(1)" }, { opacity: 0, transform: "scale(.98)" }], { duration: reduced ? DURATION.reduced : DURATION.exit, fill: "forwards" }) ?? null;
  }, [state.phase]);

  return { cardRef, contentRef, topbarRef, entrance };
}
