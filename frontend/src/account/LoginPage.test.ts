import { describe, expect, it } from "vitest";

import { HttpError } from "./api";
import { authErrorKey, googleSignupErrorKey, initialView, plausibleEmail } from "./LoginPage";

const valid = { email: "ola@example.com", name: "Ola", password: "sekret1" };

describe("authErrorKey", () => {
  it("tells a wrong e-mail or password from a taken e-mail or player name", () => {
    expect(authErrorKey(new HttpError(401), valid)).toBe("login.errors.wrongCredentials");
    expect(authErrorKey(new HttpError(409, "email_taken"), valid)).toBe("login.errors.emailTaken");
    expect(authErrorKey(new HttpError(409, "name_taken"), valid)).toBe("login.errors.nameTaken");
  });

  it("names the broken limit on a rejected registration", () => {
    expect(authErrorKey(new HttpError(400), { ...valid, name: "   " })).toBe("login.errors.emptyName");
    expect(authErrorKey(new HttpError(400), { ...valid, name: "a".repeat(51) })).toBe("login.errors.longName");
    expect(authErrorKey(new HttpError(400), { ...valid, email: "ola@example" })).toBe("login.errors.badEmail");
    expect(authErrorKey(new HttpError(400), { ...valid, name: "ż".repeat(50), password: "12345" })).toBe(
      "login.errors.shortPassword",
    );
  });

  it("falls back to a general message", () => {
    expect(authErrorKey(new HttpError(0), valid)).toBe("login.errors.failed");
    expect(authErrorKey(new HttpError(500), valid)).toBe("login.errors.failed");
    expect(authErrorKey(new HttpError(400), valid)).toBe("login.errors.failed");
  });
});

describe("initialView", () => {
  const view = (query: string) => initialView(new URLSearchParams(query));

  it("opens the login form without an error by default", () => {
    expect(view("")).toEqual({ mode: "login", error: null });
    expect(view("google=other&error=other")).toEqual({ mode: "login", error: null });
  });

  it("asks a new player back from Google for a player name", () => {
    expect(view("google=signup")).toEqual({ mode: "googleSignup", error: null });
  });

  it("tells that the Google login failed", () => {
    expect(view("error=google")).toEqual({ mode: "login", error: "login.errors.google" });
  });
});

describe("googleSignupErrorKey", () => {
  it("tells a taken name or e-mail and an expired signup apart", () => {
    expect(googleSignupErrorKey(new HttpError(409, "name_taken"), "Ola")).toBe("login.errors.nameTaken");
    expect(googleSignupErrorKey(new HttpError(409, "email_taken"), "Ola")).toBe("login.errors.emailTaken");
    expect(googleSignupErrorKey(new HttpError(401), "Ola")).toBe("login.errors.google");
  });

  it("names the broken name limit", () => {
    expect(googleSignupErrorKey(new HttpError(400), "  ")).toBe("login.errors.emptyName");
    expect(googleSignupErrorKey(new HttpError(400), "a".repeat(51))).toBe("login.errors.longName");
    expect(googleSignupErrorKey(new HttpError(400), "Ola")).toBe("login.errors.failed");
    expect(googleSignupErrorKey(new HttpError(0), "Ola")).toBe("login.errors.failed");
  });
});

describe("plausibleEmail", () => {
  it("accepts address-shaped e-mails up to 254 characters", () => {
    expect(plausibleEmail("ola@example.com")).toBe(true);
    expect(plausibleEmail("Ola.Nowak+quiz@poczta.example.pl")).toBe(true);
    expect(plausibleEmail(`${"a".repeat(242)}@example.com`)).toBe(true);
    expect(plausibleEmail(`${"a".repeat(243)}@example.com`)).toBe(false);
  });

  it("rejects anything without exactly one @, both parts and a dot in the domain", () => {
    for (const bad of ["", "ola", "ola@", "@example.com", "ola@localhost", "ola@@example.com", "a@b@example.com"]) {
      expect(plausibleEmail(bad), bad).toBe(false);
    }
  });
});
