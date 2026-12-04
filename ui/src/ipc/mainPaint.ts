import { commands } from "./generated/bindings";

/**
 * DSK-START-01 (PV2-P06): announces the main window's first paint to the host.
 * The returned function fires `window_main_ready` exactly once, after the
 * double rAF of the render it is called next to (the viewer-shell pattern),
 * including the bootstrap-failure render.
 */
export function createMainPaintAnnouncer(
  invoke: () => Promise<unknown> = () => commands.windowMainReady(),
): () => void {
  let announced = false;
  return () => {
    if (announced) return;
    announced = true;
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        void Promise.resolve(invoke()).catch(() => undefined);
      });
    });
  };
}
