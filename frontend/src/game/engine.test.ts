import { describe, expect, it } from "vitest";

import { loadDebug, saveDebug } from "./engine";

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    getItem: (k: string) => items.get(k) ?? null,
    setItem: (k: string, v: string) => void items.set(k, v),
    removeItem: (k: string) => void items.delete(k),
  };
}

describe("debug mode setting", () => {
  it("is remembered between visits on the dev server", () => {
    const storage = memoryStorage();
    expect(loadDebug(storage, true)).toBe(false);
    saveDebug(true, storage);
    expect(loadDebug(storage, true)).toBe(true);
    saveDebug(false, storage);
    expect(loadDebug(storage, true)).toBe(false);
  });

  it("is always off outside the dev server", () => {
    const storage = memoryStorage();
    saveDebug(true, storage);
    expect(loadDebug(storage, false)).toBe(false);
  });

  it("is off when storage is blocked", () => {
    const blocked = {
      getItem: (): string | null => {
        throw new Error("blocked");
      },
    };
    expect(loadDebug(blocked, true)).toBe(false);
  });
});
