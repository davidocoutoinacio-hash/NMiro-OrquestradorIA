import { useState } from "react";

/** `useState` com semente lida do `localStorage` — usado pra preferências
    pequenas de UI (tamanho de fonte do terminal/editor, quebra de linha)
    que devem sobreviver a reabrir o app, mas não merecem ida ao backend
    (não são segredo, não são estado de projeto, só conforto de UI local a
    esta máquina). Escreve de volta a cada mudança; nunca lança se o
    `localStorage` estiver indisponível/corrompido — cai no default. */
export function usePersistentState<T>(key: string, defaultValue: T) {
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = window.localStorage.getItem(key);
      return raw === null ? defaultValue : (JSON.parse(raw) as T);
    } catch {
      return defaultValue;
    }
  });

  const update = (next: T | ((current: T) => T)) => {
    setValue((current) => {
      const resolved = typeof next === "function" ? (next as (current: T) => T)(current) : next;
      try {
        window.localStorage.setItem(key, JSON.stringify(resolved));
      } catch {
        // localStorage indisponível (modo privado, quota) — preferência só
        // não persiste entre sessões, não é motivo pra quebrar a UI.
      }
      return resolved;
    });
  };

  return [value, update] as const;
}
