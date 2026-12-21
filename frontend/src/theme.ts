// Light/dark theme: follows the system setting until the player picks one, which is remembered.
// index.html applies the same rule before the first paint; keep THEME_KEY and the rule in step with it.

import { useSyncExternalStore } from "react";

export type Theme = "light" | "dark";

const THEME_KEY = "mnemozyne.theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";

/** The player's choice wins; without one (or with a stale value) the system preference decides. */
export function resolveTheme(stored: string | null, systemDark: boolean): Theme {
  if (stored === "light" || stored === "dark") return stored;
  return systemDark ? "dark" : "light";
}

export function loadTheme(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): string | null {
  try {
    return storage?.getItem(THEME_KEY) ?? null;
  } catch {
    return null; // storage blocked (e.g. private mode)
  }
}

export function saveTheme(theme: Theme, storage: Pick<Storage, "setItem"> | undefined = globalThis.localStorage) {
  try {
    storage?.setItem(THEME_KEY, theme);
  } catch {
    // storage blocked: the choice lasts until the page is left
  }
}

const listeners = new Set<() => void>();

function applyTheme(theme: Theme) {
  document.documentElement.dataset.theme = theme;
  listeners.forEach((l) => l());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  const media = matchMedia(DARK_QUERY);
  const onSystemChange = () => applyTheme(resolveTheme(loadTheme(), media.matches));
  media.addEventListener("change", onSystemChange);
  return () => {
    listeners.delete(listener);
    media.removeEventListener("change", onSystemChange);
  };
}

const getSnapshot = (): Theme =>
  document.documentElement.dataset.theme === "dark" ? "dark" : "light";

/** The current theme and a function that switches to the other one and remembers the choice. */
export function useTheme(): [Theme, () => void] {
  const theme = useSyncExternalStore(subscribe, getSnapshot);
  const toggle = () => {
    const next = theme === "dark" ? "light" : "dark";
    saveTheme(next);
    applyTheme(next);
  };
  return [theme, toggle];
}
