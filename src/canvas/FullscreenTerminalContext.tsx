import { createContext, useContext, type RefObject } from "react";

interface FullscreenTerminalContextValue {
  fullscreenNodeId?: string;
  /** Alvo real no DOM para onde o terminal em tela cheia é reparentado. Populado pelo overlay que a renderiza (`App.tsx`). */
  containerRef: RefObject<HTMLDivElement>;
  setFullscreenNodeId: (id: string | undefined) => void;
}

export const FullscreenTerminalContext = createContext<FullscreenTerminalContextValue | undefined>(undefined);

export function useFullscreenTerminal() {
  return useContext(FullscreenTerminalContext);
}
