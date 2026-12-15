import { afterEach, describe, expect, it, vi } from "vitest";

import { completeGoogleSignup, HttpError, register } from "./api";

const registration = { email: "ola@example.com", name: "Ola", password: "sekret1" };

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("register", () => {
  it("carries the server's error code on a conflict", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Response.json({ error: "email_taken" }, { status: 409 })));
    const err = await register(registration).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(HttpError);
    expect(err).toMatchObject({ status: 409, code: "email_taken" });
  });

  it("has no error code when the body is not JSON", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("", { status: 400 })));
    const err = await register(registration).catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 400, code: undefined });
  });

  it("sends the e-mail, player name and password", async () => {
    const fetch = vi.fn(async () => Response.json({ name: "Ola" }, { status: 201 }));
    vi.stubGlobal("fetch", fetch);
    expect(await register(registration)).toEqual({ name: "Ola" });
    expect(fetch).toHaveBeenCalledWith(
      "/api/auth/register",
      expect.objectContaining({ method: "POST", body: JSON.stringify(registration) }),
    );
  });
});

describe("completeGoogleSignup", () => {
  it("sends only the chosen player name", async () => {
    const fetch = vi.fn(async () => Response.json({ name: "Ola" }, { status: 201 }));
    vi.stubGlobal("fetch", fetch);
    expect(await completeGoogleSignup("Ola")).toEqual({ name: "Ola" });
    expect(fetch).toHaveBeenCalledWith(
      "/api/auth/google/complete",
      expect.objectContaining({ method: "POST", body: JSON.stringify({ name: "Ola" }) }),
    );
  });
});
