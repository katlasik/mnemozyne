import { describe, expect, it } from "vitest";

import { pageItems } from "./Pager";

describe("pageItems", () => {
  it("shows every page when there are few", () => {
    expect(pageItems(1, 3)).toEqual([1, 2, 3]);
  });

  it("marks gaps around the current window", () => {
    expect(pageItems(10, 20)).toEqual([1, null, 8, 9, 10, 11, 12, null, 20]);
  });

  it("has no gap when the window touches an end", () => {
    expect(pageItems(3, 20)).toEqual([1, 2, 3, 4, 5, null, 20]);
  });
});
