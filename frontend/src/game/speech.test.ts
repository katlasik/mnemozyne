import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { clampVolume, DEFAULT_VOLUME, loadVolume, saveVolume, Speech } from "./speech";

describe("speech prefetch", () => {
  /** A fake /api/tts: each request waits until the test answers it. */
  let requests: { text: string; signal: AbortSignal; answer: () => void }[];

  beforeEach(() => {
    requests = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(
        (_url: string, init: RequestInit) =>
          new Promise<Response>((resolve, reject) => {
            const signal = init.signal!;
            signal.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
            const text = JSON.parse(init.body as string).text as string;
            requests.push({ text, signal, answer: () => resolve(new Response(text)) });
          }),
      ),
    );
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  const flush = () => new Promise<void>((r) => setTimeout(r, 0));
  const texts = () => requests.map((r) => r.text);

  it("reuses a prefetched line when it is spoken instead of requesting it again", async () => {
    const speech = new Speech(() => false);
    speech.prefetch("pytanie 1");
    await flush();
    const spoken = speech.speak("pytanie 1"); // still in flight: waits for the same request
    requests[0].answer();
    await spoken;
    expect(texts()).toEqual(["pytanie 1"]);
  });

  it("requests the lines one after another, in order", async () => {
    const speech = new Speech(() => false);
    speech.prefetch("pytanie 1", "pytanie 2");
    await flush();
    expect(texts()).toEqual(["pytanie 1"]);
    requests[0].answer();
    await flush();
    expect(texts()).toEqual(["pytanie 1", "pytanie 2"]);
  });

  it("skips missing lines", async () => {
    const speech = new Speech(() => false);
    speech.prefetch("pytanie 1", undefined);
    await flush();
    requests[0].answer();
    await flush();
    expect(texts()).toEqual(["pytanie 1"]);
  });

  it("aborts pending requests and starts no more of them once cancelled", async () => {
    const speech = new Speech(() => false);
    speech.prefetch("pytanie 1", "pytanie 2");
    await flush();
    speech.cancelFetches();
    await flush();
    expect(requests[0].signal.aborted).toBe(true);
    expect(texts()).toEqual(["pytanie 1"]);
    // a later request for the same line is made afresh
    void speech.fetch("pytanie 1");
    expect(texts()).toEqual(["pytanie 1", "pytanie 1"]);
    expect(requests[1].signal.aborted).toBe(false);
  });
});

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
