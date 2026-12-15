import { describe, expect, it } from "vitest";

import { averageScore, formatAverage, formatGameDate } from "./ProfilePage";

describe("averageScore", () => {
  it("is the mean number of correct answers per game", () => {
    expect(averageScore([{ correct: 30 }, { correct: 25 }, { correct: 0 }])).toBeCloseTo(55 / 3);
  });

  it("is null without games", () => {
    expect(averageScore([])).toBeNull();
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
