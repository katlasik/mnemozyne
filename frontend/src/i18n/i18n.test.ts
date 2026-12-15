import { describe, expect, it } from "vitest";

import i18n, { speechT } from ".";

describe("locales", () => {
  it("define every Polish plural form", () => {
    for (const base of ["game.questionCount", "admin.total"] as const) {
      for (const n of [1, 2, 5, 12, 22, 25, 101]) {
        // a missing plural form would fall back to the raw key
        expect(i18n.t(base, { count: n })).toMatch(new RegExp(`^${n} `));
      }
    }
  });

  it("decline Polish counts", () => {
    expect(i18n.t("admin.total", { count: 1 })).toBe("1 pytanie");
    expect(i18n.t("admin.total", { count: 3 })).toBe("3 pytania");
    expect(i18n.t("admin.total", { count: 12 })).toBe("12 pytań");
    expect(i18n.t("admin.total", { count: 22 })).toBe("22 pytania");
    expect(i18n.t("admin.total", { count: 40 })).toBe("40 pytań");
    expect(i18n.t("game.seconds", { count: 3 })).toBe("3 sekundy");
  });

  it("speak the spoken lines", () => {
    expect(speechT("gameOver", { score: 3, total: 40 })).toBe("Koniec gry. Twój wynik to 3 na 40.");
  });
});
