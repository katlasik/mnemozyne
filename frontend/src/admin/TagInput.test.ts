import { describe, expect, it } from "vitest";

import { addTags, removeTag } from "./TagInput";

describe("addTags", () => {
  it("adds a typed tag after the existing ones", () => {
    expect(addTags(["sport"], "kino")).toEqual(["sport", "kino"]);
  });

  it("trims the tag and skips an empty one", () => {
    expect(addTags([], "  kino i film ")).toEqual(["kino i film"]);
    expect(addTags(["sport"], "   ")).toEqual(["sport"]);
  });

  it("adds every comma-separated tag", () => {
    expect(addTags([], "historia, sport,,kino")).toEqual(["historia", "sport", "kino"]);
  });

  it("does not add a tag twice", () => {
    expect(addTags(["sport"], "sport, kino, kino")).toEqual(["sport", "kino"]);
  });

  it("compares tags exactly", () => {
    expect(addTags(["Sport"], "sport")).toEqual(["Sport", "sport"]);
  });
});

describe("removeTag", () => {
  it("removes only the given tag", () => {
    expect(removeTag(["historia", "sport", "kino"], "sport")).toEqual(["historia", "kino"]);
  });
});
