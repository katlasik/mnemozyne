import { describe, expect, it } from "vitest";

import { chartBars, formatPercent, periodParam, share, splitTags } from "./stats";

describe("periodParam", () => {
  it("is all time unless it names the week", () => {
    expect(periodParam("week")).toBe("week");
    expect(periodParam("all")).toBe("all");
    expect(periodParam(null)).toBe("all");
    expect(periodParam("month")).toBe("all");
  });
});

const tag = (name: string, correct: number, answered: number) => ({ tag: name, correct, answered });

describe("formatPercent", () => {
  it("rounds to a whole percent", () => {
    expect(formatPercent({ correct: 3, answered: 4 })).toBe("75%");
    expect(formatPercent({ correct: 2, answered: 3 })).toBe("67%");
    expect(formatPercent({ correct: 5, answered: 5 })).toBe("100%");
  });

  it("shows a dash when nothing was answered", () => {
    expect(formatPercent({ correct: 0, answered: 0 })).toBe("–");
    expect(share({ correct: 0, answered: 0 })).toBeNull();
  });
});

describe("splitTags", () => {
  it("ranks only tags with enough answers, best first and worst first", () => {
    const tags = [tag("a", 1, 10), tag("b", 9, 10), tag("c", 4, 4), tag("d", 5, 10), tag("e", 3, 10)];
    const { best, worst } = splitTags(tags, 5);
    expect(best.map((t) => t.tag)).toEqual(["b", "d"]);
    expect(worst.map((t) => t.tag)).toEqual(["a", "e"]);
  });

  it("takes at most n of each and never the same tag twice", () => {
    const tags = Array.from({ length: 12 }, (_, i) => tag(`t${i}`, i, 11));
    const { best, worst } = splitTags(tags, 5, 5);
    expect(best.map((t) => t.tag)).toEqual(["t11", "t10", "t9", "t8", "t7"]);
    expect(worst.map((t) => t.tag)).toEqual(["t0", "t1", "t2", "t3", "t4"]);
    const one = splitTags([tag("x", 1, 5)], 5);
    expect([one.best.length, one.worst.length]).toEqual([1, 0]);
  });

  it("breaks ties by the number of answers", () => {
    const { best } = splitTags([tag("few", 5, 5), tag("many", 8, 8)], 5, 1);
    expect(best.map((t) => t.tag)).toEqual(["many"]);
  });
});

describe("chartBars", () => {
  it("scales a bar's top to the share of correct answers", () => {
    const bars = chartBars([
      { correct: 0, answered: 4 },
      { correct: 3, answered: 4 },
      { correct: 4, answered: 4 },
    ]);
    expect(bars.map((b) => b.y)).toEqual([100, 25, 0]);
  });

  it("keeps bars narrow for a few games and fills the width for many", () => {
    const few = chartBars([{ correct: 1, answered: 1 }]);
    expect(few[0].slotWidth).toBe(10);
    const many = chartBars(Array.from({ length: 20 }, () => ({ correct: 1, answered: 2 })));
    expect(many[19].slotX + many[19].slotWidth).toBeCloseTo(100);
    for (const b of many) {
      expect(b.x).toBeGreaterThan(b.slotX);
      expect(b.x + b.width).toBeLessThan(b.slotX + b.slotWidth);
    }
  });
});
