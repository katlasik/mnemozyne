import { describe, expect, it } from "vitest";

import {
  BUZZER_KEYS,
  MAX_NAME_LENGTH,
  MAX_PLAYERS,
  newGame,
  namesError,
  playerForKey,
  POINTS_RIGHT,
  POINTS_SELF_CHOSEN,
  ranking,
  START_CHANCES,
  step,
  tileView,
  winners,
  type MultiplayerEvent,
  type MultiplayerState,
} from "./multiplayer";

const NAMES = ["Ala", "Bartek", "Celina"];

function play(state: MultiplayerState, ...events: MultiplayerEvent[]): MultiplayerState {
  return events.reduce(step, state);
}

const readingDone: MultiplayerEvent = { kind: "readingDone" };
const press = (player: number): MultiplayerEvent => ({ kind: "press", player });
const choose = (player: number): MultiplayerEvent => ({ kind: "choose", player });
const right: MultiplayerEvent = { kind: "verdict", correct: true };
const wrong: MultiplayerEvent = { kind: "verdict", correct: false };
const timeout: MultiplayerEvent = { kind: "timeout" };
const next: MultiplayerEvent = { kind: "next" };

/** A wrong answer by `player` won on the buzzers, through to the next question. */
const missBy = (player: number) => [readingDone, press(player), wrong, next];

describe("namesError", () => {
  it("accepts 2 to 10 unique, non-empty names", () => {
    expect(namesError(["Ala", "Bartek"])).toBeNull();
    expect(namesError(Array.from({ length: MAX_PLAYERS }, (_, i) => `Gracz ${i}`))).toBeNull();
  });

  it("rejects too few or too many players", () => {
    expect(namesError(["Ala"])).toBe("count");
    expect(namesError(Array.from({ length: MAX_PLAYERS + 1 }, (_, i) => `Gracz ${i}`))).toBe("count");
  });

  it("rejects an empty or blank name", () => {
    expect(namesError(["Ala", "  "])).toBe("empty");
  });

  it("rejects a name over the length limit", () => {
    expect(namesError(["Ala", "x".repeat(MAX_NAME_LENGTH + 1)])).toBe("tooLong");
  });

  it("rejects the same name twice, ignoring the spaces around it", () => {
    expect(namesError(["Ala", " Ala "])).toBe("duplicate");
  });
});

describe("newGame", () => {
  it("gives the players keys in order, all their chances and no points, and reads the first question", () => {
    const state = newGame([" Ala ", "Bartek"], 10);
    expect(state.players).toEqual([
      { name: "Ala", key: { code: "KeyA", label: "A" }, points: 0, chances: START_CHANCES },
      { name: "Bartek", key: { code: "KeyD", label: "D" }, points: 0, chances: START_CHANCES },
    ]);
    expect(state.question).toBe(0);
    expect(state.turn).toEqual({ kind: "reading", assigned: null, selfChosen: false });
  });

  it("puts the first five players on A D G J L and the rest on 1 3 5 7 9", () => {
    const state = newGame(Array.from({ length: MAX_PLAYERS }, (_, i) => `Gracz ${i}`), 10);
    expect(state.players.map((p) => p.key.label)).toEqual(["A", "D", "G", "J", "L", "1", "3", "5", "7", "9"]);
    expect(state.players[4].key.code).toBe("KeyL");
    expect(state.players[9].key.code).toBe("Digit9");
    expect(playerForKey(state, "Digit9")).toBe(9);
    expect(BUZZER_KEYS).toHaveLength(MAX_PLAYERS);
  });
});

describe("playerForKey", () => {
  it("finds the player by their key, and nobody for another key", () => {
    const state = newGame(NAMES, 10);
    expect(playerForKey(state, "KeyD")).toBe(1);
    expect(playerForKey(state, "KeyJ")).toBeNull();
    expect(playerForKey(state, "KeyS")).toBeNull();
    expect(playerForKey(state, "Digit1")).toBeNull();
    // matched on the code, not on the key's character
    expect(playerForKey(state, "a")).toBeNull();
  });
});

describe("step", () => {
  it("ignores presses while the question is read", () => {
    const state = newGame(NAMES, 10);
    expect(step(state, press(0))).toBe(state);
  });

  it("opens the buzzers when the reading ends", () => {
    expect(play(newGame(NAMES, 10), readingDone).turn).toEqual({ kind: "buzzersOpen" });
  });

  it("gives the question to the first player to press and ignores the later presses", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), press(0));
    expect(state.turn).toEqual({ kind: "answering", player: 1, selfChosen: false, buzzed: true });
  });

  it("gives 10 points for a right answer and lets the player choose who answers next", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), right);
    expect(state.players[1].points).toBe(POINTS_RIGHT);
    expect(state.turn).toEqual({ kind: "choosing", chooser: 1 });
  });

  it("gives the next question straight to the chosen player, without buzzers", () => {
    let state = play(newGame(NAMES, 10), readingDone, press(1), right, choose(2));
    expect(state.question).toBe(1);
    expect(state.turn).toEqual({ kind: "reading", assigned: 2, selfChosen: false });
    expect(step(state, press(0))).toBe(state);
    state = step(state, readingDone);
    expect(state.turn).toEqual({ kind: "answering", player: 2, selfChosen: false, buzzed: false });
  });

  it("gives the chosen player 10 points for a right answer, and they choose next", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), right, choose(2), readingDone, right);
    expect(state.players[2].points).toBe(POINTS_RIGHT);
    expect(state.turn).toEqual({ kind: "choosing", chooser: 2 });
  });

  it("takes a chance from a chosen player who answers wrong, and the question after goes to the buzzers", () => {
    let state = play(newGame(NAMES, 10), readingDone, press(1), right, choose(2), readingDone, wrong);
    expect(state.players[2].chances).toBe(START_CHANCES - 1);
    expect(state.turn).toEqual({ kind: "revealing", reason: "wrong" });
    state = step(state, next);
    expect(state.turn).toEqual({ kind: "reading", assigned: null, selfChosen: false });
  });

  it("gives 20 points to a player who chose themselves and answered right, and they choose again", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), right, choose(1), readingDone, right);
    expect(state.players[1].points).toBe(POINTS_RIGHT + POINTS_SELF_CHOSEN);
    expect(state.turn).toEqual({ kind: "choosing", chooser: 1 });
  });

  it("takes a chance from a player who chose themselves and answered wrong, and goes back to the buzzers", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), right, choose(1), readingDone, wrong, next);
    expect(state.players[1]).toMatchObject({ points: POINTS_RIGHT, chances: START_CHANCES - 1 });
    expect(state.turn).toEqual({ kind: "reading", assigned: null, selfChosen: false });
  });

  it("takes a chance for a wrong answer won on the buzzers and doesn't offer the question to the others", () => {
    let state = play(newGame(NAMES, 10), readingDone, press(0), wrong);
    expect(state.players[0].chances).toBe(START_CHANCES - 1);
    expect(state.players[0].points).toBe(0);
    expect(step(state, press(1))).toBe(state);
    state = step(state, next);
    expect(state.question).toBe(1);
    expect(state.turn).toEqual({ kind: "reading", assigned: null, selfChosen: false });
  });

  it("moves on without taking a chance when nobody presses in time", () => {
    let state = play(newGame(NAMES, 10), readingDone, timeout);
    expect(state.turn).toEqual({ kind: "revealing", reason: "nobody" });
    expect(state.players.map((p) => p.chances)).toEqual([START_CHANCES, START_CHANCES, START_CHANCES]);
    state = step(state, next);
    expect(state.question).toBe(1);
    expect(state.turn.kind).toBe("reading");
  });

  it("moves on without points or a lost chance when the answer can't be judged", () => {
    let state = play(newGame(NAMES, 10), readingDone, press(1), { kind: "unjudged" });
    expect(state.turn).toEqual({ kind: "revealing", reason: "unjudged" });
    expect(state.players[1]).toMatchObject({ points: 0, chances: START_CHANCES });
    state = step(state, next);
    expect(state.turn).toEqual({ kind: "reading", assigned: null, selfChosen: false });
  });

  it("ignores a time-out once someone has pressed", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(0));
    expect(step(state, timeout)).toBe(state);
  });

  it("ignores the buzzer of a player who is out and doesn't let them be chosen", () => {
    let state = play(newGame(NAMES, 10), ...missBy(0), ...missBy(0), ...missBy(0));
    expect(state.players[0].chances).toBe(0);
    state = step(state, readingDone);
    expect(step(state, press(0))).toBe(state);
    state = play(state, press(1), right);
    expect(step(state, choose(0))).toBe(state);
    expect(step(state, choose(2)).turn).toEqual({ kind: "reading", assigned: 2, selfChosen: false });
  });

  it("ignores choosing a player who doesn't exist", () => {
    const state = play(newGame(NAMES, 10), readingDone, press(1), right);
    expect(step(state, choose(3))).toBe(state);
  });

  it("ends the game when one player is left, after the correct answer is said", () => {
    let state = play(newGame(["Ala", "Bartek"], 20), ...missBy(0), ...missBy(0), readingDone, press(0), wrong);
    expect(state.turn).toEqual({ kind: "revealing", reason: "wrong" });
    state = step(state, next);
    expect(state.turn).toEqual({ kind: "over" });
  });

  it("ends the game when the questions run out", () => {
    expect(play(newGame(NAMES, 2), readingDone, timeout, next, readingDone, timeout, next).turn)
      .toEqual({ kind: "over" });
    const lastRight = play(newGame(NAMES, 2), readingDone, timeout, next, readingDone, press(2), right);
    expect(lastRight.players[2].points).toBe(POINTS_RIGHT);
    expect(lastRight.turn).toEqual({ kind: "over" });
  });

  it("ignores every event once the game is over", () => {
    const state = play(newGame(NAMES, 1), readingDone, timeout, next);
    for (const event of [readingDone, press(0), timeout, right, choose(0), next]) {
      expect(step(state, event)).toBe(state);
    }
  });
});

const players = (points: number[], chances = [1, 1, 1, 1]) =>
  points.map((p, i) => ({ name: `${i}`, key: { code: `Digit${i}`, label: `${i}` }, points: p, chances: chances[i] }));

describe("winners", () => {
  it("is the player with the most points, not the last one standing", () => {
    expect(winners(players([30, 10], [0, 2]))).toEqual([0]);
  });

  it("is everyone tied for the most points", () => {
    expect(winners(players([20, 10, 20]))).toEqual([0, 2]);
  });
});

describe("ranking", () => {
  it("ranks the players by points, ties in the order they were entered", () => {
    expect(ranking(players([10, 30, 10, 20]))).toEqual([1, 3, 0, 2]);
  });
});

describe("tileView", () => {
  const game = newGame(NAMES, 10);

  it("lets nobody press while the question is read", () => {
    expect(tileView(game, 0)).toEqual({ lit: false, out: false, pressable: false, buzzer: false, pressed: false });
  });

  it("lets every player who is in press once the buzzers open", () => {
    const open = play({ ...game, players: withChances(game.players, 2, 0) }, readingDone);
    expect(tileView(open, 0)).toEqual({ lit: false, out: false, pressable: true, buzzer: true, pressed: false });
    expect(tileView(open, 2)).toEqual({ lit: false, out: true, pressable: false, buzzer: false, pressed: false });
  });

  it("lights the player who answers and shows their key pushed down", () => {
    const answering = play(game, readingDone, press(1));
    expect(tileView(answering, 1)).toEqual({ lit: true, out: false, pressable: false, buzzer: false, pressed: true });
    expect(tileView(answering, 0)).toEqual({ lit: false, out: false, pressable: false, buzzer: false, pressed: false });
  });

  it("doesn't show the key of a chosen player pushed down, as they didn't press it", () => {
    const answering = play(game, readingDone, press(1), right, choose(2), readingDone);
    expect(tileView(answering, 2)).toMatchObject({ lit: true, pressed: false });
  });

  it("lights the chooser and lets every player who is in be chosen", () => {
    const choosing = play(game, readingDone, press(1), right);
    expect(tileView(choosing, 1)).toEqual({ lit: true, out: false, pressable: true, buzzer: false, pressed: false });
    expect(tileView(choosing, 0)).toEqual({ lit: false, out: false, pressable: true, buzzer: false, pressed: false });
  });
});

/** `players` with `player`'s chances set to `chances`. */
function withChances(players: MultiplayerState["players"], player: number, chances: number) {
  return players.map((p, i) => (i === player ? { ...p, chances } : p));
}
