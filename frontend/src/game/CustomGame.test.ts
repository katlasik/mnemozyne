import { describe, expect, it } from "vitest";

import { availableQuestions, mistakesOption, toggleTag } from "./CustomGame";

const TAGS = [
  { tag: "historia", count: 12 },
  { tag: "kino", count: 2 },
  { tag: "sport", count: 7 },
];

describe("toggleTag", () => {
  it("checks a tag that is not checked", () => {
    expect(toggleTag(["kino"], "sport")).toEqual(["kino", "sport"]);
  });

  it("unchecks a tag that is checked", () => {
    expect(toggleTag(["kino", "sport"], "kino")).toEqual(["sport"]);
  });
});

describe("availableQuestions", () => {
  it("is unknown when no tag is checked, which means all questions", () => {
    expect(availableQuestions(TAGS, [])).toBeNull();
  });

  it("is exact for one checked tag", () => {
    expect(availableQuestions(TAGS, ["kino"])).toEqual({ count: 2, exact: true });
  });

  it("is an upper bound for several tags, which a question may share", () => {
    expect(availableQuestions(TAGS, ["historia", "kino"])).toEqual({ count: 14, exact: false });
  });

  it("ignores a checked tag that is no longer in use", () => {
    expect(availableQuestions(TAGS, ["sport", "gone"])).toEqual({ count: 7, exact: true });
    expect(availableQuestions(TAGS, ["gone"])).toBeNull();
  });
});

describe("mistakesOption", () => {
  it("is hidden from guests and while the pool size is unknown", () => {
    expect(mistakesOption(false, 3)).toBe("hidden");
    expect(mistakesOption(true, null)).toBe("hidden");
  });

  it("is disabled with an empty pool and available otherwise", () => {
    expect(mistakesOption(true, 0)).toBe("empty");
    expect(mistakesOption(true, 1)).toBe("available");
  });
});
