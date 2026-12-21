import { afterEach, describe, expect, it, vi } from "vitest";

import { ApiError, ImportRefused, importQuestions } from "./api";
import { lineErrorKey } from "./ImportButton";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("lineErrorKey", () => {
  it("names what is wrong with the line", () => {
    expect(lineErrorKey({ line: 2, error: "invalid json" })).toBe("questions.import.lineErrors.json");
    expect(lineErrorKey({ line: 3, error: "invalid answer" })).toBe("questions.import.lineErrors.answer");
    expect(lineErrorKey({ line: 4, error: "invalid tags" })).toBe("questions.import.lineErrors.tags");
    expect(lineErrorKey({ line: 5, error: "something new" })).toBe("questions.import.lineErrors.other");
  });
});

describe("importQuestions", () => {
  it("sends the file as it is and returns the report", async () => {
    const report = { added: 2, updated: 1, skipped: 0 };
    const fetch = vi.fn(async () => Response.json(report));
    vi.stubGlobal("fetch", fetch);
    const file = '{"question": "A?", "answer": "a"}\n';
    expect(await importQuestions(file)).toEqual(report);
    expect(fetch).toHaveBeenCalledWith(
      "/api/admin/questions/import",
      expect.objectContaining({ method: "POST", body: file }),
    );
  });

  it("carries the bad lines of a refused file", async () => {
    const lines = [{ line: 2, error: "invalid json" }];
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => Response.json({ error: "invalid lines", bad_lines: 31, lines }, { status: 400 })),
    );
    const err = await importQuestions("x").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ImportRefused);
    expect(err).toMatchObject({ lines, total: 31 });
  });

  it("fails with the status when not logged in", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("", { status: 401 })));
    const err = await importQuestions("x").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 401 });
  });
});
