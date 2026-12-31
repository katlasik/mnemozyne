import { afterEach, describe, expect, it, vi } from "vitest";

import { answerUrl, fetchExpected, mistakesUrl, questionsUrl, readyUrl } from "./api";

describe("readyUrl", () => {
  it("sends the ids comma-separated, in order", () => {
    expect(readyUrl(["b1", "a2"])).toBe("/api/questions/ready?ids=b1%2Ca2");
  });
});

describe("questionsUrl", () => {
  it("asks for all questions when no tag is chosen", () => {
    expect(questionsUrl({ count: 20, tags: [] })).toBe("/api/questions?count=20");
  });

  it("joins the chosen tags with commas", () => {
    const url = new URL(questionsUrl({ count: 10, tags: ["sport", "kino i film"] }), "http://localhost");
    expect(url.pathname).toBe("/api/questions");
    expect(url.searchParams.get("count")).toBe("10");
    expect(url.searchParams.get("tags")).toBe("sport,kino i film");
  });

  it("encodes characters that would break the query string", () => {
    expect(questionsUrl({ count: 5, tags: ["a&b=c"] })).toBe("/api/questions?count=5&tags=a%26b%3Dc");
  });

  it("asks for a round from the player's mistakes only when chosen", () => {
    expect(questionsUrl({ count: 4, tags: [], mistakes: true })).toBe("/api/questions?count=4&mistakes=true");
    expect(questionsUrl({ count: 4, tags: [], mistakes: false })).toBe("/api/questions?count=4");
  });
});

describe("mistakesUrl", () => {
  it("counts the whole pool without tags and only the tagged questions with them", () => {
    expect(mistakesUrl([])).toBe("/api/questions/mistakes");
    expect(mistakesUrl(["sport", "kino"])).toBe("/api/questions/mistakes?tags=sport%2Ckino");
  });
});

describe("answerUrl", () => {
  it("has no game when the game is not saved", () => {
    expect(answerUrl("q 1", null)).toBe("/api/answer/q%201");
  });

  it("names the saved game", () => {
    expect(answerUrl("q 1", 42)).toBe("/api/answer/q%201?game=42");
  });
});

describe("fetchExpected", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("asks the judge with an empty answer and returns the correct one", async () => {
    const fetch = vi.fn(() => Promise.resolve(Response.json({ correct: false, expected: "Paryż" })));
    vi.stubGlobal("fetch", fetch);
    expect(await fetchExpected("q1")).toBe("Paryż");
    expect(fetch).toHaveBeenCalledWith("/api/judge", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id: "q1", answer: "" }),
    });
  });

  it("fails when the judge does", async () => {
    vi.stubGlobal("fetch", () => Promise.resolve(new Response(null, { status: 503 })));
    await expect(fetchExpected("q1")).rejects.toThrow("503");
  });
});
