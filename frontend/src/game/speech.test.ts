import { describe, expect, it, vi } from "vitest";

import { clampVolume, DEFAULT_VOLUME, loadVolume, saveVolume } from "./speech";

describe("volume", () => {
  it("clamps to 0..1 and reads numeric strings", () => {
    expect(clampVolume(1.5)).toBe(1);
    expect(clampVolume(-1)).toBe(0);
    expect(clampVolume("0.4")).toBe(0.4);
    expect(clampVolume(0)).toBe(0);
  });

  it("falls back to the default for anything unreadable", () => {
    expect(clampVolume(null)).toBe(DEFAULT_VOLUME);
    expect(clampVolume("")).toBe(DEFAULT_VOLUME);
    expect(clampVolume("loud")).toBe(DEFAULT_VOLUME);
    expect(clampVolume(NaN)).toBe(DEFAULT_VOLUME);
  });

  it("round-trips through storage", () => {
    const data = new Map<string, string>();
    const storage = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => data.set(k, v) };
    expect(loadVolume(storage)).toBe(DEFAULT_VOLUME);
    saveVolume(0.35, storage);
    expect(loadVolume(storage)).toBe(0.35);
  });

  it("survives blocked storage", () => {
    const blocked = {
      getItem: vi.fn(() => {
        throw new Error("blocked");
      }),
      setItem: vi.fn(() => {
        throw new Error("blocked");
      }),
    };
    expect(() => saveVolume(0.5, blocked)).not.toThrow();
    expect(loadVolume(blocked)).toBe(DEFAULT_VOLUME);
  });
});
