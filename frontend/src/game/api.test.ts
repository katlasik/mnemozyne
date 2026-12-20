import { afterEach, describe, expect, it, vi } from "vitest";

import { warmUp } from "./api";

describe("warmUp", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("posts to /api/warm-up and resolves when both workers are ready", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    await warmUp();
    expect(fetch).toHaveBeenCalledWith("/api/warm-up", { method: "POST" });
  });

  it("asks again while a worker is still starting", async () => {
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(new Response(null, { status: 202 }))
      .mockResolvedValueOnce(new Response(null, { status: 202 }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    await warmUp();
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  it("rejects when a worker could not be reached", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null, { status: 503 })));
    await expect(warmUp()).rejects.toThrow("503");
  });
});
