import { describe, expect, it } from "vitest";

import { ApiError } from "./api";
import { saveErrorKey } from "./QuestionForm";

describe("saveErrorKey", () => {
  it("names the field the server refused", () => {
    expect(saveErrorKey(new ApiError("invalid question", 400)).key).toBe("questions.errors.emptyQuestion");
    expect(saveErrorKey(new ApiError("invalid answer", 400)).key).toBe("questions.errors.emptyAnswer");
    expect(saveErrorKey(new ApiError("invalid tags", 400)).key).toBe("questions.errors.invalidTag");
  });

  it("falls back to the raw message for a refusal it does not know", () => {
    expect(saveErrorKey(new ApiError("toString", 400))).toEqual({ key: "questions.errors.saveFailed", message: "toString" });
  });

  it("recognises a duplicate and a deleted question", () => {
    expect(saveErrorKey(new ApiError("duplicate", 409)).key).toBe("questions.errors.duplicate");
    expect(saveErrorKey(new ApiError("not found", 404)).key).toBe("questions.errors.notFound");
  });
});
