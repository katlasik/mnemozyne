// The rules of the multiplayer buzzer game on one computer (ADR 0051, amended by 0054 and 0055), as a pure state
// machine: `step` takes the state and an event and returns the next state, without timers, audio or React. The game
// loop that reads the questions, records the answers and asks the judge feeds it the events and shows its state.

export const MIN_PLAYERS = 2;
export const MAX_PLAYERS = 10;
export const MAX_NAME_LENGTH = 20;
export interface BuzzerKey {
  /** The `KeyboardEvent.code` of the key, the same whatever the layout, Shift, Caps Lock or AltGr. */
  code: string;
  /** What the tile shows. */
  label: string;
}
/**
 * The buzzer keys, given to the players in the order they were entered (ADR 0053): no two of them touch, so players
 * don't get in each other's way. Up to 5 players all play on the home row, the rest on the number row.
 */
export const BUZZER_KEYS: readonly BuzzerKey[] = [
  ..."ADGJL".split("").map((letter) => ({ code: `Key${letter}`, label: letter })),
  ..."13579".split("").map((digit) => ({ code: `Digit${digit}`, label: digit })),
];
export const START_CHANCES = 3;
/** Points for a right answer to a question won on the buzzers or given by another player. */
export const POINTS_RIGHT = 10;
/** Points for a right answer to a question the player chose for themselves. */
export const POINTS_SELF_CHOSEN = 20;
/** How long the buzzers stay open before the question counts as nobody's. */
export const BUZZER_MS = 5000;
/**
 * Every question goes to the buzzers until a player has this many right answers; from then on a right answer chooses
 * who answers next (ADR 0054).
 */
export const RIGHT_TO_CHOOSE = 3;

export interface Player {
  name: string;
  key: BuzzerKey;
  points: number;
  chances: number;
  /** How many questions the player answered right. */
  right: number;
}

export type Turn =
  /**
   * The host reads the question; `assigned` is the player chosen for it, or null when it goes to the buzzers.
   * `switched` when it goes to the buzzers after a chosen player's question, so the host first says the buzzers are
   * back (ADR 0055).
   */
  | { kind: "reading"; assigned: number | null; selfChosen: boolean; switched: boolean }
  /** The reading has ended and the first player to press gets the question. */
  | { kind: "buzzersOpen" }
  /**
   * `player` answers the question; `selfChosen` when they chose it for themselves, `buzzed` when they won it on the
   * buzzers rather than being chosen.
   */
  | { kind: "answering"; player: number; selfChosen: boolean; buzzed: boolean }
  /**
   * `chooser` answered right and says who answers the next question; `switched` when they won the question on the
   * buzzers, so the host first says that the player who answers right now chooses, and how (ADR 0055).
   */
  | { kind: "choosing"; chooser: number; switched: boolean }
  /**
   * After a wrong answer or when nobody pressed, the host says the correct answer; after an answer the judge couldn't
   * judge, that it failed. Then the next question, which goes to the buzzers; `chosen` when the player who answered
   * had been chosen, so the buzzers come back.
   */
  | { kind: "revealing"; reason: "wrong" | "nobody" | "unjudged"; chosen: boolean }
  | { kind: "over" };

export interface MultiplayerState {
  players: Player[];
  /** The index of the current question. */
  question: number;
  /** How many questions the game has. */
  questions: number;
  turn: Turn;
}

export type MultiplayerEvent =
  | { kind: "readingDone" }
  | { kind: "press"; player: number }
  | { kind: "timeout" }
  | { kind: "verdict"; correct: boolean }
  /** The judge failed: nobody gains points or loses a chance, and the next question goes to the buzzers. */
  | { kind: "unjudged" }
  /** The chooser named `player`, as the LLM heard it. */
  | { kind: "choose"; player: number }
  | { kind: "next" };

export type NamesError = "count" | "empty" | "tooLong" | "duplicate";

/** What is wrong with the entered player names, or null when they can start a game. */
export function namesError(names: readonly string[]): NamesError | null {
  if (names.length < MIN_PLAYERS || names.length > MAX_PLAYERS) return "count";
  const trimmed = names.map((name) => name.trim());
  if (trimmed.some((name) => name === "")) return "empty";
  if (trimmed.some((name) => name.length > MAX_NAME_LENGTH)) return "tooLong";
  if (new Set(trimmed).size !== trimmed.length) return "duplicate";
  return null;
}

/**
 * A new game: every player gets the next buzzer key, no points, no right answers and all their chances; the first
 * question is read.
 */
export function newGame(names: readonly string[], questions: number): MultiplayerState {
  const players = names.map((name, i) => ({
    name: name.trim(),
    key: BUZZER_KEYS[i],
    points: 0,
    chances: START_CHANCES,
    right: 0,
  }));
  return { players, question: 0, questions, turn: reading(null, false, false) };
}

/** The player whose buzzer key has this `KeyboardEvent.code`, or null. */
export function playerForKey(state: MultiplayerState, code: string): number | null {
  const player = state.players.findIndex((p) => p.key.code === code);
  return player < 0 ? null : player;
}

/** The number on a player's tile, by which they can be chosen (ADR 0054): 1 for the first player entered. */
export function playerNumber(player: number): number {
  return player + 1;
}

export function isOut(player: Player): boolean {
  return player.chances <= 0;
}

/** How a player's tile shows. */
export interface TileView {
  /** The player has the question or chooses who answers the next one. */
  lit: boolean;
  out: boolean;
  /** The buzzers are open and the player can press theirs, by key or by tapping the tile. */
  pressable: boolean;
  /** The player won the question by pressing their buzzer, so their key shows pushed down. */
  pressed: boolean;
}

export function tileView(state: MultiplayerState, player: number): TileView {
  const turn = state.turn;
  const lit =
    (turn.kind === "answering" && turn.player === player) || (turn.kind === "choosing" && turn.chooser === player);
  const active = isActive(state, player);
  const pressable = active && turn.kind === "buzzersOpen";
  const pressed = turn.kind === "answering" && turn.buzzed && turn.player === player;
  return { lit, out: !active, pressable, pressed };
}

/** The next state after `event`; an event that doesn't fit the current turn changes nothing. */
export function step(state: MultiplayerState, event: MultiplayerEvent): MultiplayerState {
  const turn = state.turn;
  switch (event.kind) {
    case "readingDone":
      if (turn.kind !== "reading") return state;
      if (turn.assigned === null) return { ...state, turn: { kind: "buzzersOpen" } };
      return {
        ...state,
        turn: { kind: "answering", player: turn.assigned, selfChosen: turn.selfChosen, buzzed: false },
      };
    case "press":
      if (turn.kind !== "buzzersOpen" || !isActive(state, event.player)) return state;
      return { ...state, turn: { kind: "answering", player: event.player, selfChosen: false, buzzed: true } };
    case "timeout":
      if (turn.kind !== "buzzersOpen") return state;
      return { ...state, turn: { kind: "revealing", reason: "nobody", chosen: false } };
    case "verdict": {
      if (turn.kind !== "answering") return state;
      if (event.correct) {
        const points = turn.selfChosen ? POINTS_SELF_CHOSEN : POINTS_RIGHT;
        const scored = (p: Player) => ({ ...p, points: p.points + points, right: p.right + 1 });
        const players = update(state.players, turn.player, scored);
        const next = { ...state, players };
        if (isOver(next)) return { ...next, turn: { kind: "over" } };
        if (!choosingActive(next)) {
          return { ...next, question: state.question + 1, turn: reading(null, false, false) };
        }
        return { ...next, turn: { kind: "choosing", chooser: turn.player, switched: turn.buzzed } };
      }
      const players = update(state.players, turn.player, (p) => ({ ...p, chances: p.chances - 1 }));
      return { ...state, players, turn: { kind: "revealing", reason: "wrong", chosen: !turn.buzzed } };
    }
    case "unjudged":
      if (turn.kind !== "answering") return state;
      return { ...state, turn: { kind: "revealing", reason: "unjudged", chosen: !turn.buzzed } };
    case "choose":
      if (turn.kind !== "choosing" || !isActive(state, event.player)) return state;
      return {
        ...state,
        question: state.question + 1,
        turn: reading(event.player, event.player === turn.chooser, false),
      };
    case "next":
      if (turn.kind !== "revealing") return state;
      if (isOver(state)) return { ...state, turn: { kind: "over" } };
      return { ...state, question: state.question + 1, turn: reading(null, false, turn.chosen) };
  }
}

/** Whether a right answer chooses who answers next: once any player, out or not, has RIGHT_TO_CHOOSE right answers. */
function choosingActive(state: MultiplayerState): boolean {
  return state.players.some((p) => p.right >= RIGHT_TO_CHOOSE);
}

/** The game ends when at most one player is left or the current question was the last one. */
function isOver(state: MultiplayerState): boolean {
  const left = state.players.filter((p) => !isOut(p)).length;
  return left <= 1 || state.question + 1 >= state.questions;
}

/** The players with the most points; more than one is a shared win. */
export function winners(players: readonly Player[]): number[] {
  const best = Math.max(...players.map((p) => p.points));
  return players.flatMap((p, i) => (p.points === best ? [i] : []));
}

/** The player indices ranked by points, most first; ties keep the order the players were entered in. */
export function ranking(players: readonly Player[]): number[] {
  return players.map((_, i) => i).sort((a, b) => players[b].points - players[a].points);
}

function reading(assigned: number | null, selfChosen: boolean, switched: boolean): Turn {
  return { kind: "reading", assigned, selfChosen, switched };
}

function isActive(state: MultiplayerState, player: number): boolean {
  const p = state.players[player];
  return p !== undefined && !isOut(p);
}

function update(players: readonly Player[], index: number, change: (p: Player) => Player): Player[] {
  return players.map((p, i) => (i === index ? change(p) : p));
}
