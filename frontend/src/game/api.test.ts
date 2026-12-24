import { describe, expect, it } from "vitest";

import { answerUrl, questionsUrl, readyUrl } from "./api";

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
});

describe("answerUrl", () => {
  it("has no game when the game is not saved", () => {
    expect(answerUrl("q 1", null)).toBe("/api/answer/q%201");
  });

  it("names the saved game", () => {
    expect(answerUrl("q 1", 42)).toBe("/api/answer/q%201?game=42");
  });
});
