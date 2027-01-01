import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import i18n from "../i18n";
import { newGame, step, type MultiplayerEvent, type MultiplayerState } from "./multiplayer";
import type { PlayedQuestion } from "./multiplayerGame";
import { buzzerPress, EndResults, HeardChoice, TurnPrompt } from "./MultiplayerPage";

afterEach(cleanup);

const play = (state: MultiplayerState, ...events: MultiplayerEvent[]) => events.reduce(step, state);
const game = newGame(["Ala", "Bartek"], 2);
/** A right answer by `player`, won on the buzzers. */
const winBy = (player: number): MultiplayerEvent[] => [
  { kind: "readingDone" },
  { kind: "press", player },
  { kind: "verdict", correct: true },
];

describe("a buzzer press", () => {
  const press = (init: KeyboardEventInit, target: HTMLElement = document.body) => {
    let player: number | null = null;
    target.addEventListener("keydown", (e) => (player = buzzerPress(game, e)), { once: true });
    target.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));
    return player;
  };

  it("is matched on the key's code, whatever character it types", () => {
    expect(press({ code: "KeyA", key: "a" })).toBe(0);
    expect(press({ code: "KeyD", key: "D", shiftKey: true })).toBe(1);
    // AltGr+A on the Polish layout, which Windows also reports as Ctrl+Alt
    expect(press({ code: "KeyA", key: "ą", modifierAltGraph: true })).toBe(0);
    expect(press({ code: "KeyA", key: "ą", modifierAltGraph: true, ctrlKey: true, altKey: true })).toBe(0);
    expect(press({ code: "KeyS", key: "a" })).toBeNull();
  });

  it("ignores shortcuts with Ctrl, Meta or Alt, so the browser still gets them", () => {
    expect(press({ code: "KeyD", key: "d", ctrlKey: true })).toBeNull();
    expect(press({ code: "KeyL", key: "l", metaKey: true })).toBeNull();
    expect(press({ code: "KeyA", key: "a", altKey: true })).toBeNull();
  });

  it("ignores a held key repeating", () => {
    expect(press({ code: "KeyA", key: "a", repeat: true })).toBeNull();
  });

  it("ignores typing in a text field", () => {
    const input = document.body.appendChild(document.createElement("input"));
    expect(press({ code: "KeyA", key: "a" }, input)).toBeNull();
    input.remove();
  });
});

describe("the turn prompt", () => {
  it("asks the player who answered right to choose", () => {
    const chooses = play(newGame(["Ala", "Bartek"], 5), ...winBy(1), ...winBy(1), ...winBy(1));
    render(<TurnPrompt game={chooses} played={[]} />);
    expect(screen.getByText(i18n.t("game.multiplayer.prompt.choosing", { name: "Bartek" }))).toBeTruthy();
  });

  it("gives the correct answer when nobody pressed", () => {
    const nobody = play(game, { kind: "readingDone" }, { kind: "timeout" });
    const played: PlayedQuestion[] = [
      { questionId: "q1", question: "?", expected: "Wisła", player: null, correct: null },
    ];
    render(<TurnPrompt game={nobody} played={played} />);
    expect(screen.getByText(i18n.t("game.multiplayer.prompt.nobodyAnswer", { answer: "Wisła" }))).toBeTruthy();
  });
});

describe("what was heard of a choice", () => {
  const chooses = play(newGame(["Ala", "Bartek"], 5), ...winBy(1), ...winBy(1), ...winBy(1));

  it("is shown while the player chooses", () => {
    render(<HeardChoice game={chooses} heard="trzy" />);
    expect(screen.getByText(i18n.t("game.multiplayer.heard", { transcript: "trzy" }))).toBeTruthy();
  });

  it("says so when nothing was heard", () => {
    render(<HeardChoice game={chooses} heard="" />);
    expect(screen.getByText(i18n.t("game.multiplayer.heardNothing"))).toBeTruthy();
  });

  it("is hidden before anything was heard and once the choice is made", () => {
    const { container } = render(<HeardChoice game={chooses} heard={null} />);
    expect(container.textContent).toBe("");
    const chosen = step(chooses, { kind: "choose", player: 0 });
    render(<HeardChoice game={chosen} heard="Ala" />);
    expect(container.textContent).toBe("");
  });
});

describe("the end results", () => {
  it("name a shared win", () => {
    const tie = play(
      game,
      { kind: "readingDone" },
      { kind: "press", player: 0 },
      { kind: "verdict", correct: false },
      { kind: "next" },
    );
    render(<EndResults game={tie} played={[]} />);
    expect(screen.getByText(i18n.t("game.multiplayer.end.tie", { names: "Ala, Bartek" }))).toBeTruthy();
  });

  it("rank the players and show the winner, who answered each question and the explanation of a wrong answer", () => {
    const won = play(game, ...winBy(1));
    const played: PlayedQuestion[] = [
      { questionId: "q1", question: "Stolica Polski?", expected: "Warszawa", player: 1, correct: true },
      {
        questionId: "q2",
        question: "Najdłuższa rzeka?",
        expected: "Wisła",
        player: 0,
        correct: false,
        given: "Odra",
        explanation: "Najdłuższa rzeka Polski to Wisła, nie Odra.",
      },
    ];
    render(<EndResults game={won} played={played} />);
    expect(screen.getByText(i18n.t("game.multiplayer.end.winner", { name: "Bartek" }))).toBeTruthy();
    expect(screen.getByText(i18n.t("game.multiplayer.end.right", { name: "Bartek" }))).toBeTruthy();
    expect(screen.getByText(i18n.t("game.correctAnswer", { answer: "Warszawa" }))).toBeTruthy();
    expect(screen.getByText("Najdłuższa rzeka Polski to Wisła, nie Odra.")).toBeTruthy();
    const ranked = screen.getAllByRole("listitem").slice(0, 2).map((li) => li.querySelector(".name")?.textContent);
    expect(ranked).toEqual(["Bartek", "Ala"]);
  });

  it("show each player's chances left as lit LEDs on the end screen", () => {
    const over = { ...game, players: game.players.map((p, i) => (i === 0 ? { ...p, chances: 1 } : p)) };
    render(<EndResults game={over} played={[]} />);
    const ala = screen.getByText("Ala").closest("li")!;
    expect([...ala.querySelectorAll(".led")].map((led) => led.classList.contains("on"))).toEqual([true, false, false]);
    expect(ala.querySelector(".chances")!.getAttribute("aria-label"))
      .toBe(i18n.t("game.multiplayer.chances", { count: 1 }));
  });
});
