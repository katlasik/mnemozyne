import { afterEach, describe, expect, it, vi } from "vitest";

import { fetchRanking, rankingUrl } from "./api";

describe("rankingUrl", () => {
  it("asks for all questions when no tag is chosen", () => {
    expect(rankingUrl([])).toBe("/api/ranking");
  });

  it("joins the chosen tags with commas and encodes them", () => {
    expect(rankingUrl(["sport", "a&b"])).toBe("/api/ranking?tags=sport%2Ca%26b");
  });
});

describe("fetchRanking", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("returns the server's lists", async () => {
    const easiest = [{ question: "a?", expected: "a", answered: 5, correct: 5 }];
    const ranking = { min_answers: 5, easiest, hardest: [] };
    const fetch = vi.fn(async () => new Response(JSON.stringify(ranking)));
    vi.stubGlobal("fetch", fetch);
    expect(await fetchRanking(["sport"])).toEqual(ranking);
    expect(fetch).toHaveBeenCalledWith("/api/ranking?tags=sport", { signal: undefined });
  });

  it("throws on an error status", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("", { status: 500 })));
    await expect(fetchRanking([])).rejects.toThrow("500");
  });
});
