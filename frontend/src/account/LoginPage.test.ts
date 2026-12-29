import { describe, expect, it } from "vitest";

import { HttpError } from "./api";
import { authErrorKey, googleErrorKey, plausibleEmail, strongPassword } from "./LoginPage";

const valid = { email: "ola@example.com", name: "Ola", password: "sekret12" };

describe("authErrorKey", () => {
  it("tells a wrong e-mail or password from a taken e-mail or player name", () => {
    expect(authErrorKey(new HttpError(401), valid)).toBe("login.errors.wrongCredentials");
    expect(authErrorKey(new HttpError(409, "email_taken"), valid)).toBe("login.errors.emailTaken");
    expect(authErrorKey(new HttpError(409, "name_taken"), valid)).toBe("login.errors.nameTaken");
  });

  it("asks to confirm the address when the password was right but the account is unconfirmed", () => {
    expect(authErrorKey(new HttpError(403, "email_not_confirmed"), valid)).toBe("login.errors.notConfirmed");
    expect(authErrorKey(new HttpError(403), valid)).toBe("login.errors.failed");
  });

  it("names the broken limit on a rejected registration", () => {
    expect(authErrorKey(new HttpError(400), { ...valid, name: "   " })).toBe("login.errors.emptyName");
    expect(authErrorKey(new HttpError(400), { ...valid, name: "a".repeat(51) })).toBe("login.errors.longName");
    expect(authErrorKey(new HttpError(400), { ...valid, email: "ola@example" })).toBe("login.errors.badEmail");
    expect(authErrorKey(new HttpError(400, "weak_password"), valid)).toBe("login.errors.weakPassword");
  });

  it("tells a wrong or expired code from the mail", () => {
    expect(authErrorKey(new HttpError(400, "invalid_code"), valid)).toBe("login.errors.invalidCode");
  });

  it("falls back to a general message", () => {
    expect(authErrorKey(new HttpError(0), valid)).toBe("login.errors.failed");
    expect(authErrorKey(new HttpError(500), valid)).toBe("login.errors.failed");
    expect(authErrorKey(new HttpError(400), valid)).toBe("login.errors.failed");
  });
});

describe("googleErrorKey", () => {
  it("tells an e-mail that has a password account from other failures", () => {
    expect(googleErrorKey(null)).toBe(null);
    expect(googleErrorKey("google_email_taken")).toBe("login.errors.googleEmailTaken");
    expect(googleErrorKey("google_failed")).toBe("login.errors.googleFailed");
    expect(googleErrorKey("anything else")).toBe("login.errors.googleFailed");
  });
});

describe("strongPassword", () => {
  it("needs eight characters with a letter of any alphabet and a digit", () => {
    for (const good of ["sekret12", "ąęśćżźół1", "12345678ż"]) expect(strongPassword(good), good).toBe(true);
    for (const weak of ["", "sekret1", "ąęś123", "sekretne", "12345678", "!@#$%^&*1"]) {
      expect(strongPassword(weak), weak).toBe(false);
    }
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
