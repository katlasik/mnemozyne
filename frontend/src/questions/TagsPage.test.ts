import { describe, expect, it } from "vitest";

import { ApiError } from "./api";
import { jobActive, jobPercent, tagErrorKey } from "./TagsPage";

describe("tagErrorKey", () => {
  it("recognises a taken name, a deleted tag and the refused fields", () => {
    expect(tagErrorKey(new ApiError("duplicate", 409)).key).toBe("tags.errors.duplicate");
    expect(tagErrorKey(new ApiError("not found", 404)).key).toBe("tags.errors.notFound");
    expect(tagErrorKey(new ApiError("invalid name", 400)).key).toBe("tags.errors.invalidName");
    expect(tagErrorKey(new ApiError("invalid description", 400)).key).toBe("tags.errors.longDescription");
  });

  it("falls back to the raw message", () => {
    expect(tagErrorKey(new Error("offline"))).toEqual({ key: "tags.errors.failed", message: "offline" });
  });
});

describe("the auto-tagging job", () => {
  it("is active only while running or stopping", () => {
    expect(["running", "stopping"].every((s) => jobActive(s as never))).toBe(true);
    expect(["idle", "stopped", "finished", "failed"].some((s) => jobActive(s as never))).toBe(false);
  });

  it("reports its progress in whole percent", () => {
    const status = { state: "running" as const, done: 1, total: 3, tagged: 1, failed: 0 };
    expect(jobPercent(status)).toBe(33);
    expect(jobPercent({ ...status, done: 0, total: 0 })).toBe(0);
  });
});
