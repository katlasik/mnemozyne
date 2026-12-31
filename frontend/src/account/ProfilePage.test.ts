import { describe, expect, it } from "vitest";

import type { GameAnswer } from "./api";
import { averageScore, formatAverage, formatGameDate, lastPageOf, shownAnswers } from "./ProfilePage";

describe("averageScore", () => {
  it("is the mean number of correct answers per game", () => {
    expect(averageScore(55, 3)).toBeCloseTo(55 / 3);
  });

  it("is null without games", () => {
    expect(averageScore(0, 0)).toBeNull();
  });
});

describe("lastPageOf", () => {
  it("counts a partly filled page as a page", () => {
    expect(lastPageOf(41, 20)).toBe(3);
    expect(lastPageOf(40, 20)).toBe(2);
  });

  it("is the first page without games", () => {
    expect(lastPageOf(0, 20)).toBe(1);
  });
});

describe("shownAnswers", () => {
  const answer = (question: string, correct: boolean): GameAnswer => ({
    question,
    expected: "",
    transcript: "",
    correct,
    explanation: null,
    article: null,
  });
  const answers = [answer("a", true), answer("b", false), answer("c", true), answer("d", false)];

  it("keeps only the wrong answers, in order, when asked to", () => {
    expect(shownAnswers(answers, true).map((a) => a.question)).toEqual(["b", "d"]);
  });

  it("keeps every answer otherwise", () => {
    expect(shownAnswers(answers, false)).toEqual(answers);
  });
});

describe("profile formatting", () => {
  it("writes the average the Polish way, with at most one decimal", () => {
    expect(formatAverage(55 / 3)).toBe("18,3");
    expect(formatAverage(20)).toBe("20");
  });

  it("writes the date of a game in Polish", () => {
    expect(formatGameDate("2026-12-15T18:05:00Z", "UTC")).toMatch(/^15 gru 2026.*18:05$/);
  });
});
