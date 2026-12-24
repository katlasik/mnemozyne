import { describe, expect, it } from "vitest";

import {
  confirmsName,
  deleteErrorKey,
  loggedOut,
  passwordErrorKey,
  renameErrorKey,
} from "./AccountSettings";
import { HttpError } from "./api";

describe("renameErrorKey", () => {
  it("tells a taken name from a broken limit", () => {
    expect(renameErrorKey(new HttpError(409, "name_taken"), "Ola")).toBe("login.errors.nameTaken");
    expect(renameErrorKey(new HttpError(400), "  ")).toBe("login.errors.emptyName");
    expect(renameErrorKey(new HttpError(400), "a".repeat(51))).toBe("login.errors.longName");
  });

  it("falls back to a general message", () => {
    expect(renameErrorKey(new HttpError(400), "Ola")).toBe("login.errors.failed");
    expect(renameErrorKey(new HttpError(0), "Ola")).toBe("login.errors.failed");
  });
});

describe("passwordErrorKey", () => {
  it("tells a wrong current password from a weak new one", () => {
    expect(passwordErrorKey(new HttpError(401, "wrong_password"))).toBe("profile.settings.password.wrong");
    expect(passwordErrorKey(new HttpError(400, "weak_password"))).toBe("login.errors.weakPassword");
    expect(passwordErrorKey(new HttpError(400))).toBe("login.errors.failed");
    expect(passwordErrorKey(new HttpError(500))).toBe("login.errors.failed");
  });
});

describe("loggedOut", () => {
  it("is a 401 that is not about the current password", () => {
    expect(loggedOut(new HttpError(401))).toBe(true);
    expect(loggedOut(new HttpError(401, "wrong_password"))).toBe(false);
    expect(loggedOut(new HttpError(400))).toBe(false);
    expect(loggedOut(new Error("x"))).toBe(false);
  });
});

describe("confirmsName", () => {
  it("accepts the player name trimmed and in any case", () => {
    expect(confirmsName("Ola", "Ola")).toBe(true);
    expect(confirmsName("  oLA ", "Ola")).toBe(true);
    expect(confirmsName("ŻANETA", "Żaneta")).toBe(true);
  });

  it("rejects anything else", () => {
    expect(confirmsName("", "Ola")).toBe(false);
    expect(confirmsName("Ol", "Ola")).toBe(false);
    expect(confirmsName("Ola2", "Ola")).toBe(false);
  });
});

describe("deleteErrorKey", () => {
  it("tells a name that does not match from a failure", () => {
    expect(deleteErrorKey(new HttpError(400))).toBe("profile.settings.delete.mismatch");
    expect(deleteErrorKey(new HttpError(0))).toBe("login.errors.failed");
  });
});
