import { createContext, useContext, type ReactNode } from "react";

export type ActiveSessionIdRef = { readonly current: string | null };

const ActiveSessionRefContext = createContext<ActiveSessionIdRef | null>(null);

export interface ActiveSessionProviderProps {
  sessionIdRef: ActiveSessionIdRef;
  children: ReactNode;
}

/** Exposes the live active session ref so unmounted async handlers never post notices into another account's session. */
export function ActiveSessionProvider({ sessionIdRef, children }: ActiveSessionProviderProps) {
  return (
    <ActiveSessionRefContext.Provider value={sessionIdRef}>
      {children}
    </ActiveSessionRefContext.Provider>
  );
}

export function useActiveSessionIdRef(): ActiveSessionIdRef | null {
  return useContext(ActiveSessionRefContext);
}
