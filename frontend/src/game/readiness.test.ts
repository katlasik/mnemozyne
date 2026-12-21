import { describe, expect, it } from "vitest";

import { waitingFor } from "./readiness";

describe("waitingFor", () => {
  it("waits for every service that is not up", () => {
    expect(waitingFor({ llm: false, speech: false })).toEqual(["llm", "speech"]);
    expect(waitingFor({ llm: true, speech: false })).toEqual(["speech"]);
    expect(waitingFor({ llm: false, speech: true })).toEqual(["llm"]);
  });

  it("waits for nothing when all are up", () => {
    expect(waitingFor({ llm: true, speech: true })).toEqual([]);
  });

  it("waits for the server when it did not answer", () => {
    expect(waitingFor(null)).toEqual(["server"]);
  });
});
