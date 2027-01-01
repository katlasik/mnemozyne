import { describe, expect, it } from "vitest";

import i18n, { speechT } from ".";

describe("locales", () => {
  it("define every Polish plural form", () => {
    for (const base of ["game.questionCount", "questions.total", "profile.gameCount", "tags.total", "game.multiplayer.chances"] as const) {
      for (const n of [1, 2, 5, 12, 22, 25, 101]) {
        // a missing plural form would fall back to the raw key
        expect(i18n.t(base, { count: n })).toMatch(new RegExp(`^${n} `));
      }
    }
    for (const base of ["game.multiplayer.rules.keys", "game.multiplayer.rules.choose"] as const) {
      for (const n of [1, 2, 5, 12, 22, 25, 101]) {
        expect(i18n.t(base, { count: n })).toMatch(new RegExp(` ${n} `));
      }
    }
    const spokenPlurals = [
      "rules.questions",
      "rules.answer",
      "multiplayer.rules.keys",
      "multiplayer.rules.points",
      "multiplayer.rules.choose",
      "multiplayer.rules.self",
    ] as const;
    for (const base of spokenPlurals) {
      for (const n of [1, 2, 5, 12, 22, 25, 101]) {
        expect(speechT(base, { count: n })).toMatch(new RegExp(` ${n} `));
      }
    }
    for (const n of [1, 2, 5, 12, 22, 25, 101]) {
      expect(i18n.t("game.quickGame", { count: n })).toMatch(new RegExp(`^<num>${n}</num> <noun>pyta`));
    }
  });

  it("decline Polish counts", () => {
    expect(i18n.t("questions.total", { count: 1 })).toBe("1 pytanie");
    expect(i18n.t("questions.total", { count: 3 })).toBe("3 pytania");
    expect(i18n.t("questions.total", { count: 12 })).toBe("12 pytań");
    expect(i18n.t("questions.total", { count: 22 })).toBe("22 pytania");
    expect(i18n.t("questions.total", { count: 40 })).toBe("40 pytań");
    expect(i18n.t("game.quickGame", { count: 30 })).toBe("<num>30</num> <noun>pytań</noun>");
    expect(i18n.t("profile.gameCount", { count: 1 })).toBe("1 gra");
    expect(i18n.t("profile.gameCount", { count: 3 })).toBe("3 gry");
    expect(i18n.t("profile.gameCount", { count: 5 })).toBe("5 gier");
    expect(i18n.t("tags.total", { count: 22 })).toBe("22 tagi");
    expect(i18n.t("game.multiplayer.chances", { count: 0 })).toBe("0 szans");
    expect(i18n.t("game.multiplayer.chances", { count: 1 })).toBe("1 szansa");
    expect(i18n.t("game.multiplayer.chances", { count: 3 })).toBe("3 szanse");
    expect(i18n.t("tags.confirmDelete", { name: "kino", count: 1 })).toBe("Usunąć tag „kino”? Straci go 1 pytanie.");
    expect(i18n.t("tags.confirmDelete", { name: "kino", count: 3 })).toBe("Usunąć tag „kino”? Stracą go 3 pytania.");
    expect(i18n.t("tags.confirmDelete", { name: "kino", count: 0 })).toBe("Usunąć tag „kino”? Straci go 0 pytań.");
    expect(i18n.t("tags.renameNote", { count: 5 })).toBe("Nowa nazwa zmieni się we wszystkich 5 pytaniach.");
  });

  it("speak the spoken lines", () => {
    expect(speechT("gameOver", { score: 3, total: 40 })).toBe("Koniec gry. Twój wynik to 3 na 40.");
    expect(speechT("multiplayer.answers", { name: "Ala" })).toBe("Odpowiada: Ala.");
    expect(speechT("multiplayer.choose", { name: "Ala" })).toBe(
      "Ala, powiedz, kto odpowie na następne pytanie: imię albo numer gracza. Możesz też wybrać siebie.",
    );
    expect(speechT("multiplayer.chooseOpponent", { name: "Ala" })).toMatch(/^Ala, powiedz, .* ty czy przeciwnik\./);
    expect(speechT("multiplayer.chooseSwitched", { name: "Ala" })).toBe(
      "Teraz wybiera ten, kto odpowiedział dobrze. Ala, powiedz, kto odpowie na następne pytanie: imię albo numer " +
        "gracza. Żeby wybrać siebie, powiedz: na siebie.",
    );
    expect(speechT("multiplayer.chooseSwitchedOpponent", { name: "Ala" })).toMatch(
      /^Teraz wybiera ten, kto odpowiedział dobrze\. Ala, .* przeciwnik albo na siebie\./,
    );
    expect(speechT("multiplayer.buzzersAgain")).toMatch(/^Następne pytanie znowu jest dla wszystkich\./);
    expect(speechT("multiplayer.unclear")).toBe("Nie rozumiem, kogo wybierasz. Powiedz jeszcze raz.");
    expect(speechT("multiplayer.chosenOut", { name: "Bartek" })).toBe("Bartek już nie gra. Wybierz kogoś innego.");
    expect(speechT("multiplayer.tie", { names: "Ala, Bartek" })).toBe("Koniec gry. Remis. Wygrywają: Ala, Bartek.");
    expect(speechT("multiplayer.rules.keys", { count: 3 })).toBe(
      "Każdy z was ma swój klawisz, pokazany na kafelku, i 3 szanse, czyli zielone lampki.",
    );
    expect(speechT("multiplayer.rules.points", { count: 10 })).toMatch(/^Dobra odpowiedź daje 10 punktów, /);
    expect(speechT("multiplayer.rules.choose", { count: 3 })).toMatch(/^Kiedy ktoś zbierze 3 dobre odpowiedzi, /);
    expect(speechT("multiplayer.rules.self", { count: 20 })).toBe("Kto wybierze siebie i odpowie dobrze, dostaje 20 punktów.");
    expect(speechT("multiplayer.rules.self", { count: 1 })).toBe("Kto wybierze siebie i odpowie dobrze, dostaje 1 punkt.");
    expect(speechT("rules.questions", { count: 1 })).toBe("Runda ma 1 pytanie.");
    expect(speechT("rules.questions", { count: 30 })).toBe("Runda ma 30 pytań.");
    expect(speechT("rules.answer", { count: 3 })).toMatch(/Masz na to 3 sekundy\.$/);
    expect(speechT("rules.answer", { count: 5 })).toMatch(/Masz na to 5 sekund\.$/);
  });
});
