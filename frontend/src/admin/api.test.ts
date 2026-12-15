import { describe, expect, it } from "vitest";

import { exportUrl } from "./api";

describe("exportUrl", () => {
  it("has no query string when no filter is set", () => {
    expect(exportUrl({ q: "", source: "", tag: "" })).toBe("/api/admin/questions/export");
  });

  it("passes only the filters that are set, encoded", () => {
    expect(exportUrl({ q: "50% & więcej", source: "", tag: "sport" })).toBe(
      "/api/admin/questions/export?q=50%25+%26+wi%C4%99cej&tag=sport",
    );
    expect(exportUrl({ q: "", source: "s79e12", tag: "" })).toBe("/api/admin/questions/export?source=s79e12");
  });
});
