import { describe, expect, it } from "vitest";

import { loadTheme, resolveTheme, saveTheme } from "./theme";

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    getItem: (k: string) => items.get(k) ?? null,
    setItem: (k: string, v: string) => void items.set(k, v),
  };
}

describe("theme", () => {
  it("follows the system until the player picks one", () => {
    expect(resolveTheme(null, false)).toBe("light");
    expect(resolveTheme(null, true)).toBe("dark");
  });

  it("keeps the player's choice whatever the system says", () => {
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
  });

  it("ignores a stored value it does not know", () => {
    expect(resolveTheme("sepia", true)).toBe("dark");
  });

  it("is remembered between visits", () => {
    const storage = memoryStorage();
    expect(loadTheme(storage)).toBeNull();
    saveTheme("dark", storage);
    expect(loadTheme(storage)).toBe("dark");
  });

  it("is not remembered when storage is blocked", () => {
    const blocked = {
      getItem: (): string | null => {
        throw new Error("blocked");
      },
    };
    expect(loadTheme(blocked)).toBeNull();
  });
});
