import { describe, expect, it } from "vitest";

import { HttpError } from "./api";
import { resetErrorKey } from "./ResetPasswordPage";

describe("resetErrorKey", () => {
  it("tells a dead link from a weak password", () => {
    expect(resetErrorKey(new HttpError(400, "invalid_link"))).toBe("reset.invalidLink");
    expect(resetErrorKey(new HttpError(400, "weak_password"))).toBe("login.errors.weakPassword");
  });

  it("falls back to a general message", () => {
    expect(resetErrorKey(new HttpError(400))).toBe("login.errors.failed");
    expect(resetErrorKey(new HttpError(0))).toBe("login.errors.failed");
  });
});
