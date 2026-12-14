import { describe, expect, it } from "vitest";

import i18n from ".";
import en from "./locales/en.json";
import pl from "./locales/pl.json";

const PLURAL_SUFFIX = /_(zero|one|two|few|many|other)$/;

/** Flattened keys with plural suffixes folded (pl has _few/_many, en doesn't). */
function keys(obj: object, prefix = ""): Set<string> {
  const out = new Set<string>();
  for (const [k, v] of Object.entries(obj)) {
    const path = prefix + k.replace(PLURAL_SUFFIX, "");
    if (v && typeof v === "object") keys(v, `${path}.`).forEach((x) => out.add(x));
    else out.add(path);
  }
  return out;
}

describe("locales", () => {
  it("define the same keys", () => {
    expect([...keys(en)].sort()).toEqual([...keys(pl)].sort());
  });

  it("define every plural form each language needs", () => {
    for (const [lng, base] of [
      ["pl", "game.questionCount"],
      ["pl", "admin.total"],
      ["en", "admin.total"],
    ] as const) {
      const t = i18n.getFixedT(lng);
      for (const n of [1, 2, 5, 12, 22, 25, 101]) {
        // a missing plural form would fall back to the raw key
        expect(t(base, { count: n })).toMatch(new RegExp(`^${n} `));
      }
    }
  });

  it("decline Polish counts", () => {
    const t = i18n.getFixedT("pl");
    expect(t("admin.total", { count: 1 })).toBe("1 pytanie");
    expect(t("admin.total", { count: 3 })).toBe("3 pytania");
    expect(t("admin.total", { count: 12 })).toBe("12 pytań");
    expect(t("admin.total", { count: 22 })).toBe("22 pytania");
    expect(t("admin.total", { count: 40 })).toBe("40 pytań");
    expect(t("game.seconds", { count: 3 })).toBe("3 sekundy");
  });

  it("speak in Polish whatever the UI language", async () => {
    const { speechT } = await import(".");
    await i18n.changeLanguage("en");
    expect(speechT("gameOver", { score: 3, total: 40 })).toBe("Koniec gry. Twój wynik to 3 na 40.");
  });
});
