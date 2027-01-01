import { describe, expect, it } from "vitest";

import { withoutHints } from "./hints";

describe("withoutHints", () => {
  it("drops an IPA hint and the space before it", () => {
    expect(withoutHints("Opera Carmen /ˈkarmɛ̃n/ została skomponowana przez jakiego kompozytora?")).toBe(
      "Opera Carmen została skomponowana przez jakiego kompozytora?",
    );
  });

  it("drops a hint in Polish letters, also before punctuation and at the end", () => {
    expect(withoutHints("Kto napisał Fausta, Goethe /Gete/?")).toBe("Kto napisał Fausta, Goethe?");
    expect(withoutHints("Gdzie leży Worcester /ˈwʊstə/")).toBe("Gdzie leży Worcester");
  });

  it("drops every hint, also one with spaces inside", () => {
    expect(withoutHints("Czy The Beatles /ðə ˈbiːtəlz/ grali w Worcesterze /ˈwʊstə/?")).toBe(
      "Czy The Beatles grali w Worcesterze?",
    );
  });

  it("leaves slashes that aren't hints alone", () => {
    for (const text of ["Ile to 100 km/h w m/s?", "Ile to 1 / 2 + 1 / 4?", "Czy i/lub to spójnik?", "Co to /etc?"]) {
      expect(withoutHints(text)).toBe(text);
    }
  });

  it("drops hints from an answer and from a sentence generated with inflected hints", () => {
    expect(withoutHints("Bruno Schulz /Szulc/")).toBe("Bruno Schulz");
    expect(withoutHints("Ilustracje zrobił Bruno Schulz /Szulc/, a nie Brunona Schulza /Szulca/.")).toBe(
      "Ilustracje zrobił Bruno Schulz, a nie Brunona Schulza.",
    );
  });

  it("leaves a question without hints unchanged", () => {
    expect(withoutHints("Kto napisał Pana Tadeusza?")).toBe("Kto napisał Pana Tadeusza?");
  });
});
