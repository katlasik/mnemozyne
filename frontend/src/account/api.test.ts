import { afterEach, describe, expect, it, vi } from "vitest";

import { changePassword, completeGoogleSignup, deleteAccount, HttpError, register } from "./api";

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

describe("account settings", () => {
  it("leaves the current password out when there is none", async () => {
    const fetch = vi.fn(async () => new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    await changePassword(undefined, "nowe hasło");
    await changePassword("stare", "nowe hasło");
    const sent = (body: unknown) => expect.objectContaining({ method: "POST", body: JSON.stringify(body) });
    expect(fetch).toHaveBeenNthCalledWith(1, "/api/account/password", sent({ new: "nowe hasło" }));
    expect(fetch).toHaveBeenNthCalledWith(2, "/api/account/password", sent({ current: "stare", new: "nowe hasło" }));
  });

  it("carries the wrong-password code", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Response.json({ error: "wrong_password" }, { status: 401 })));
    const err = await changePassword("złe", "nowe hasło").catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 401, code: "wrong_password" });
  });

  it("deletes with the typed player name", async () => {
    const fetch = vi.fn(async () => new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    expect(await deleteAccount("Ola")).toBeNull();
    expect(fetch).toHaveBeenCalledWith(
      "/api/account",
      expect.objectContaining({ method: "DELETE", body: JSON.stringify({ confirm_name: "Ola" }) }),
    );
  });
});
