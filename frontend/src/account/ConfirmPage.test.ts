import { describe, expect, it, vi } from "vitest";

import { HttpError } from "./api";
import { confirmErrorKey, confirmOnce } from "./ConfirmPage";

describe("confirmErrorKey", () => {
  it("tells a broken or expired link from one already used", () => {
    expect(confirmErrorKey(new HttpError(400, "invalid_link"))).toBe("confirm.invalidLink");
    expect(confirmErrorKey(new HttpError(409, "already_confirmed"))).toBe("confirm.alreadyConfirmed");
  });

  it("falls back to a general message", () => {
    expect(confirmErrorKey(new HttpError(0))).toBe("confirm.failed");
    expect(confirmErrorKey(new HttpError(500))).toBe("confirm.failed");
  });
});

describe("confirmOnce", () => {
  it("sends each token to the server only once", async () => {
    const send = vi.fn(async () => ({ name: "Ola" }));
    const first = confirmOnce("t1", send);
    expect(confirmOnce("t1", send)).toBe(first);
    expect(await first).toEqual({ name: "Ola" });
    await confirmOnce("t2", send);
    expect(send.mock.calls).toEqual([["t1"], ["t2"]]);
  });
});
