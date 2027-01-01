import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import i18n, { speechT } from "../i18n";
import type { AnswerResult, ChoicePlayer, ChoiceResult, PublicQuestion } from "./api";
import { AFTER_VERDICT_MS, RECORD_TAIL_MS, RULES_MS, type GameView } from "./engine";
import { BUZZER_MS, newGame, POINTS_RIGHT, POINTS_SELF_CHOSEN, RIGHT_TO_CHOOSE, START_CHANCES } from "./multiplayer";
import {
  CHOICE_INSTRUCTION_MS,
  CHOICE_RECORD_MS,
  chooseInstruction,
  choicePlayers,
  MultiplayerGame,
  multiplayerRulesItems,
  multiplayerRulesSpeech,
} from "./multiplayerGame";

// Fakes for the speech, the microphone and the server, so the loop runs without audio or network.
const fake = vi.hoisted(() => ({
  spoken: [] as string[],
  sounds: [] as string[],
  /** The host keeps speaking: `speak` doesn't end. */
  speaking: false,
  /** Piper fails: `speak` says nothing and resolves to false. */
  speechFails: false,
  speechStopped: false,
  micClosed: false,
  questions: [] as PublicQuestion[],
  submitAnswer: (() => Promise.reject(new Error("no verdict set"))) as () => Promise<AnswerResult>,
  fetchExpected: vi.fn<(id: string) => Promise<string>>(),
  /** Ends the recording of a choice being listened to with speech; null while none is. Answers are heard at once. */
  say: null as (() => void) | null,
  /** The time each recording other than an answer was given. */
  listened: [] as number[],
  /** How long the fake speakers take to go quiet after a line. */
  settleMs: 0,
  choosePlayer: vi.fn<(audio: Float32Array, chooser: number, players: readonly ChoicePlayer[]) => Promise<ChoiceResult>>(),
}));

vi.mock("./speech", () => ({
  loadVolume: () => 1,
  Speech: class {
    unlock() {}
    prefetch() {}
    fetch() {
      return Promise.resolve();
    }
    speak(text: string) {
      if (fake.speechFails) return Promise.resolve(false);
      fake.spoken.push(text);
      return fake.speaking ? new Promise<boolean>(() => {}) : Promise.resolve(true);
    }
    playGood() {
      fake.sounds.push("good");
      return Promise.resolve();
    }
    playBad() {
      fake.sounds.push("bad");
      return Promise.resolve();
    }
    playBuzzersOpen() {
      fake.sounds.push("buzzers");
      return Promise.resolve();
    }
    settled() {
      return fake.settleMs ? new Promise<void>((r) => setTimeout(r, fake.settleMs)) : Promise.resolve();
    }
    stop() {
      fake.speechStopped = true;
    }
    cancelFetches() {}
  },
}));

vi.mock("./mic", async () => ({
  WHISPER_RATE: 16000,
  // an empty recording is silence
  heardSpeech: (samples: Float32Array) => samples.length > 0,
  Mic: class {
    open() {
      return Promise.resolve();
    }
    async record(ms: number, tailMs: number, abort: Promise<unknown>) {
      const { ANSWER_MS } = await import("./engine");
      if (ms === ANSWER_MS) return new Float32Array(1);
      fake.listened.push(ms);
      return new Promise<Float32Array>((resolve) => {
        // silence until the time is up, or speech when the test says so
        const timer = setTimeout(() => done(0), ms + tailMs);
        const done = (samples: number) => {
          clearTimeout(timer);
          fake.say = null;
          resolve(new Float32Array(samples));
        };
        fake.say = () => done(1);
        void abort.then(() => done(0));
      });
    }
    close() {
      fake.micClosed = true;
    }
  },
}));

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  fetchQuestions: () => Promise.resolve(fake.questions),
  fetchReady: (ids: readonly string[]) => Promise.resolve({ ready: ids.length, percent: 100 }),
  submitAnswer: () => fake.submitAnswer(),
  fetchExpected: (id: string) => fake.fetchExpected(id),
  choosePlayer: (audio: Float32Array, chooser: number, players: readonly ChoicePlayer[]) =>
    fake.choosePlayer(audio, chooser, players),
  fetchExplanations: (asked: readonly unknown[]) => Promise.resolve(asked.map(() => null)),
}));

vi.mock("./engine", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./engine")>()),
  browserSupported: () => true,
}));

const NAMES = ["Ala", "Bartek", "Celina"];
const QUESTIONS: PublicQuestion[] = [
  { id: "q1", question: "Stolica Francji?" },
  { id: "q2", question: "Stolica Polski?" },
  { id: "q3", question: "Stolica Włoch?" },
];
/** Enough questions for a player to reach RIGHT_TO_CHOOSE right answers and choose who answers the next one. */
const MORE_QUESTIONS: PublicQuestion[] = Array.from({ length: RIGHT_TO_CHOOSE + 4 }, (_, i) => ({
  id: `m${i}`,
  question: `Pytanie ${i + 1}?`,
}));
const view: GameView = { level() {}, timerStart() {}, timerStop() {}, timerReset() {} };

const verdict = (correct: boolean): AnswerResult => ({ transcript: "Lyon", correct, expected: "Paryż" });

/** Lets the loop run as far as it gets without time passing. */
async function settle() {
  for (let i = 0; i < 20; i++) await vi.advanceTimersByTimeAsync(0);
}

describe("MultiplayerGame", () => {
  let game: MultiplayerGame;
  const turn = () => game.getSnapshot().game!.turn;
  const players = () => game.getSnapshot().game!.players;

  /** Starts a game of `questions` and runs it until the buzzers of the first question open (or the rules are read). */
  function begin(questions = QUESTIONS) {
    fake.questions = questions;
    void game.start(NAMES, { count: questions.length, tags: [] });
    return settle();
  }

  /** Starts a game of `questions` past the rules, which are dropped from what was spoken, until the first buzzers. */
  async function start(questions = QUESTIONS) {
    await begin(questions);
    if (game.getSnapshot().rules) game.dismissRules();
    await settle();
    expect(fake.spoken.shift()).toBe(multiplayerRulesSpeech());
  }

  beforeEach(() => {
    vi.useFakeTimers();
    fake.spoken = [];
    fake.sounds = [];
    fake.speaking = false;
    fake.speechFails = false;
    fake.speechStopped = false;
    fake.micClosed = false;
    fake.fetchExpected.mockReset();
    fake.say = null;
    fake.listened = [];
    fake.settleMs = 0;
    fake.choosePlayer.mockReset();
    game = new MultiplayerGame(view);
  });

  afterEach(() => {
    game.stop();
    vi.useRealTimers();
  });

  it("reads the rules before the first question and closes them when the reading ends", async () => {
    fake.questions = QUESTIONS;
    void game.start(NAMES, { count: QUESTIONS.length, tags: [] });
    await settle();
    expect(fake.spoken).toEqual([multiplayerRulesSpeech(), "Stolica Francji?"]);
    expect(game.getSnapshot().rules).toBeNull();
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  it("shows the rules while they are read, and a skip stops the reading and starts the first question", async () => {
    fake.speaking = true;
    await begin();
    expect(game.getSnapshot().rules).toEqual({ countdown: null });
    expect(fake.spoken).toEqual([multiplayerRulesSpeech()]);
    fake.speaking = false;
    game.dismissRules();
    await settle();
    expect(fake.speechStopped).toBe(true);
    expect(game.getSnapshot().rules).toBeNull();
    expect(fake.spoken).toEqual([multiplayerRulesSpeech(), "Stolica Francji?"]);
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  it("shows the rules for RULES_MS when they can't be read aloud", async () => {
    fake.speechFails = true;
    await begin();
    expect(game.getSnapshot().rules).toEqual({ countdown: RULES_MS });
    await vi.advanceTimersByTimeAsync(RULES_MS);
    await settle();
    expect(game.getSnapshot().rules).toBeNull();
    expect(turn().kind).not.toBe("reading");
  });

  it("closes the rules when the game is stopped during them", async () => {
    fake.speaking = true;
    await begin();
    game.stop();
    await settle();
    expect(game.getSnapshot().rules).toBeNull();
    expect(fake.spoken).toEqual([multiplayerRulesSpeech()]);
  });

  it("reads the question, then opens the buzzers", async () => {
    await start();
    expect(game.getSnapshot().screen).toBe("game");
    expect(fake.spoken).toEqual(["Stolica Francji?"]);
    expect(fake.sounds).toEqual(["buzzers"]);
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  it("gives the question to the first player who presses and ignores the others", async () => {
    fake.submitAnswer = () => new Promise(() => {}); // the judge doesn't answer yet
    await start();
    game.press(1);
    game.press(0);
    await settle();
    expect(turn()).toEqual({ kind: "answering", player: 1, selfChosen: false, buzzed: true });
    expect(fake.spoken).toContain(speechT("multiplayer.answers", { name: "Bartek" }));
    expect(fake.spoken).not.toContain(speechT("multiplayer.answers", { name: "Ala" }));
    expect(game.getSnapshot().status).toBe("checking");
  });

  it("ignores a press while the question is read", async () => {
    fake.speaking = true; // neither the rules nor the question end by themselves
    await begin();
    game.dismissRules();
    await settle();
    expect(turn().kind).toBe("reading");
    game.press(0);
    expect(turn().kind).toBe("reading");
  });

  it("says the correct answer when nobody presses in time, and moves to the next question", async () => {
    fake.fetchExpected.mockResolvedValue("Paryż");
    await start();
    await vi.advanceTimersByTimeAsync(BUZZER_MS);
    await settle();
    expect(fake.fetchExpected).toHaveBeenCalledWith("q1");
    expect(fake.spoken.slice(1, 3)).toEqual([speechT("multiplayer.nobody"), "Paryż"]);
    expect(game.getSnapshot().played).toEqual([
      { questionId: "q1", question: "Stolica Francji?", expected: "Paryż", player: null, correct: null },
    ]);
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().game!.question).toBe(1);
    expect(fake.spoken.at(-1)).toBe("Stolica Polski?");
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  it("moves on without the answer when it can't be fetched", async () => {
    fake.fetchExpected.mockRejectedValue(new Error("down"));
    vi.spyOn(console, "error").mockImplementation(() => {});
    await start();
    await vi.advanceTimersByTimeAsync(BUZZER_MS);
    await settle();
    expect(fake.spoken.slice(1)).toEqual([speechT("multiplayer.nobody")]);
    expect(game.getSnapshot().played[0].expected).toBe("");
  });

  it("gives points for a right answer and sends the next question to the buzzers while nobody has 3 right", async () => {
    fake.submitAnswer = () => Promise.resolve(verdict(true));
    await start();
    game.press(1);
    await settle();
    expect(fake.sounds).toContain("good");
    expect(players()[1].points).toBe(10);
    expect(game.getSnapshot().verdict).toEqual({ kind: "good" });
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().game!.question).toBe(1);
    expect(fake.spoken.at(-1)).toBe("Stolica Polski?");
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  /** Bartek wins RIGHT_TO_CHOOSE questions on the buzzers and starts choosing who answers the next one. */
  async function untilBartekChooses() {
    fake.submitAnswer = () => Promise.resolve(verdict(true));
    await start(MORE_QUESTIONS);
    for (let i = 0; i < RIGHT_TO_CHOOSE; i++) {
      game.press(1);
      await settle();
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
    }
    expect(turn()).toEqual({ kind: "choosing", chooser: 1, switched: true });
  }

  /** The chooser says something the language model takes for `result`. */
  async function say(result: ChoiceResult) {
    fake.choosePlayer.mockResolvedValueOnce(result);
    fake.say!();
    await settle();
  }

  /** Bartek chooses Celina, who answers right and chooses who answers the next question: a choice without a switch. */
  async function untilCelinaChooses() {
    await untilBartekChooses();
    await say({ transcript: "Celina", player: 3 });
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(turn()).toEqual({ kind: "choosing", chooser: 2, switched: false });
  }

  it("explains choosing right away when it switches on from the buzzers, and listens after it", async () => {
    await untilBartekChooses();
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.chooseSwitched", { name: "Bartek" }));
    expect(fake.listened).toEqual([CHOICE_RECORD_MS]);
  });

  it("doesn't explain a choice that follows a choice: it listens at once, without telling the player to choose", async () => {
    await untilCelinaChooses();
    expect(fake.spoken).not.toContain(speechT("multiplayer.chooseSwitched", { name: "Celina" }));
    expect(fake.spoken).not.toContain(speechT("multiplayer.choose", { name: "Celina" }));
    expect(fake.listened.at(-1)).toBe(CHOICE_INSTRUCTION_MS);
  });

  it("says the buzzers are back when a chosen player answers wrong, and explains choosing again at the next switch",
    async () => {
      await untilBartekChooses();
      fake.submitAnswer = () => Promise.resolve(verdict(false));
      await say({ transcript: "Celina", player: 3 });
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
      const question = MORE_QUESTIONS[RIGHT_TO_CHOOSE + 1].question;
      expect(fake.spoken.slice(-2)).toEqual([speechT("multiplayer.buzzersAgain"), question]);
      expect(turn()).toEqual({ kind: "buzzersOpen" });
      fake.submitAnswer = () => Promise.resolve(verdict(true));
      game.press(0);
      await settle();
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
      expect(turn()).toEqual({ kind: "choosing", chooser: 0, switched: true });
      expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.chooseSwitched", { name: "Ala" }));
    },
  );

  it("gives the next question to the player the chooser named", async () => {
    await untilBartekChooses();
    fake.submitAnswer = () => new Promise(() => {});
    await say({ transcript: "Celina", player: 3 });
    const [, chooser, sent] = fake.choosePlayer.mock.calls[0];
    expect(chooser).toBe(2);
    expect(sent).toEqual([
      { number: 1, name: "Ala", out: false },
      { number: 2, name: "Bartek", out: false },
      { number: 3, name: "Celina", out: false },
    ]);
    expect(game.getSnapshot().game!.question).toBe(RIGHT_TO_CHOOSE);
    expect(fake.spoken.slice(-2)).toEqual([speechT("multiplayer.answers", { name: "Celina" }), "Pytanie 4?"]);
    expect(turn()).toEqual({ kind: "answering", player: 2, selfChosen: false, buzzed: false });
  });

  it("says how to choose a later time only after 10 s without a choice, and listens on", async () => {
    await untilCelinaChooses();
    await vi.advanceTimersByTimeAsync(CHOICE_INSTRUCTION_MS - 1);
    expect(fake.spoken).not.toContain(speechT("multiplayer.choose", { name: "Celina" }));
    await vi.advanceTimersByTimeAsync(RECORD_TAIL_MS + 1);
    await settle();
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.choose", { name: "Celina" }));
    expect(fake.listened.slice(-2)).toEqual([CHOICE_INSTRUCTION_MS, CHOICE_RECORD_MS]);
    fake.submitAnswer = () => new Promise(() => {});
    await say({ transcript: "na siebie", player: 3 });
    expect(turn()).toEqual({ kind: "answering", player: 2, selfChosen: true, buzzed: false });
  });

  it("says when the choice is unclear and listens again", async () => {
    await untilBartekChooses();
    await say({ transcript: "hm", player: null });
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.unclear"));
    expect(turn()).toEqual({ kind: "choosing", chooser: 1, switched: true });
    fake.submitAnswer = () => new Promise(() => {});
    await say({ transcript: "Ala", player: 1 });
    expect(turn()).toEqual({ kind: "answering", player: 0, selfChosen: false, buzzed: false });
  });

  it("shows what was heard until the choice is made", async () => {
    await untilBartekChooses();
    expect(game.getSnapshot().heard).toBeNull();
    await say({ transcript: "cze", player: null });
    expect(game.getSnapshot().heard).toBe("cze");
    fake.submitAnswer = () => new Promise(() => {});
    await say({ transcript: "trzy", player: 3 });
    expect(game.getSnapshot().heard).toBeNull();
  });

  it("listens for a switched-on choice only once the rule has left the speakers", async () => {
    fake.settleMs = 300;
    await untilBartekChooses();
    expect(fake.listened).toEqual([]);
    await vi.advanceTimersByTimeAsync(fake.settleMs);
    await settle();
    expect(fake.listened).toEqual([CHOICE_RECORD_MS]);
  });

  it("listens for a choice after a choice only once the verdict's sound has left the speakers", async () => {
    fake.settleMs = 300;
    await untilBartekChooses();
    await vi.advanceTimersByTimeAsync(fake.settleMs);
    await settle();
    fake.choosePlayer.mockResolvedValueOnce({ transcript: "Celina", player: 3 });
    fake.say!();
    await settle();
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(turn()).toEqual({ kind: "choosing", chooser: 2, switched: false });
    const listened = fake.listened.length;
    await vi.advanceTimersByTimeAsync(fake.settleMs - 1);
    await settle();
    expect(fake.listened.length).toBe(listened);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(fake.listened.slice(listened)).toEqual([CHOICE_INSTRUCTION_MS]);
  });

  it("listens again only once the host's line has left the speakers", async () => {
    await untilBartekChooses();
    fake.settleMs = 300;
    await say({ transcript: "hm", player: null });
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.unclear"));
    expect(fake.listened).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(fake.settleMs);
    await settle();
    expect(fake.listened).toHaveLength(2);
  });

  it("takes a failed request for an unclear choice", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    await untilBartekChooses();
    fake.choosePlayer.mockRejectedValueOnce(new Error("LLM down"));
    fake.say!();
    await settle();
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.unclear"));
    expect(turn()).toEqual({ kind: "choosing", chooser: 1, switched: true });
  });

  it("says when the named player is out and listens again", async () => {
    fake.submitAnswer = () => Promise.resolve(verdict(false));
    await start(MORE_QUESTIONS.concat(MORE_QUESTIONS, MORE_QUESTIONS));
    for (let i = 0; i < START_CHANCES; i++) {
      game.press(0);
      await settle();
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
    }
    expect(players()[0].chances).toBe(0);
    fake.submitAnswer = () => Promise.resolve(verdict(true));
    for (let i = 0; i < RIGHT_TO_CHOOSE; i++) {
      game.press(1);
      await settle();
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
    }
    await say({ transcript: "Ala", player: 1 });
    expect(fake.choosePlayer.mock.calls[0][2][0]).toEqual({ number: 1, name: "Ala", out: true });
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.chosenOut", { name: "Ala" }));
    expect(turn()).toEqual({ kind: "choosing", chooser: 1, switched: true });
  });

  it("takes a chance for a wrong answer, says the correction and opens the buzzers for the next question", async () => {
    fake.submitAnswer = () => Promise.resolve(verdict(false));
    await start();
    game.press(0);
    await settle();
    expect(players()[0]).toMatchObject({ points: 0, chances: START_CHANCES - 1 });
    expect(fake.sounds).toContain("bad");
    expect(fake.spoken.at(-1)).toBe("Paryż");
    expect(game.getSnapshot().played[0]).toMatchObject({ player: 0, correct: false, given: "Lyon" });
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().game!.question).toBe(1);
    expect(turn()).toEqual({ kind: "buzzersOpen" });
    expect(fake.spoken).not.toContain(speechT("multiplayer.buzzersAgain"));
  });

  it("says when a wrong answer puts the player out", async () => {
    fake.submitAnswer = () => Promise.resolve(verdict(false));
    await start();
    for (let i = 0; i < START_CHANCES - 1; i++) {
      game.press(0);
      await settle();
      await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
      await settle();
    }
    expect(fake.spoken).not.toContain(speechT("multiplayer.out", { name: "Ala" }));
    // the last question: the game ends after it, but the player still hears they're out
    game.press(0);
    await settle();
    expect(players()[0].chances).toBe(START_CHANCES - 3);
    expect(fake.spoken).toContain(speechT("multiplayer.out", { name: "Ala" }));
  });

  it("changes neither points nor chances when the answer can't be judged", async () => {
    fake.submitAnswer = () => Promise.reject(new Error("judge down"));
    vi.spyOn(console, "error").mockImplementation(() => {});
    await start();
    game.press(1);
    await settle();
    expect(players()[1]).toMatchObject({ points: 0, chances: START_CHANCES });
    expect(game.getSnapshot().verdict).toEqual({ kind: "error" });
    expect(fake.spoken.at(-1)).toBe(speechT("judgeFailed"));
    expect(game.getSnapshot().played[0]).toMatchObject({ player: 1, correct: null, expected: "" });
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().game!.question).toBe(1);
    expect(turn()).toEqual({ kind: "buzzersOpen" });
  });

  it("ends with the winner after the last question", async () => {
    fake.submitAnswer = () => Promise.resolve(verdict(true));
    await start(QUESTIONS.slice(0, 1));
    game.press(2);
    await settle();
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().screen).toBe("end");
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.winner", { name: "Celina" }));
  });

  it("ends with a shared win when the best players have the same points", async () => {
    fake.fetchExpected.mockResolvedValue("Paryż");
    await start(QUESTIONS.slice(0, 1));
    await vi.advanceTimersByTimeAsync(BUZZER_MS);
    await settle();
    await vi.advanceTimersByTimeAsync(AFTER_VERDICT_MS);
    await settle();
    expect(game.getSnapshot().screen).toBe("end");
    expect(fake.spoken.at(-1)).toBe(speechT("multiplayer.tie", { names: "Ala, Bartek, Celina" }));
  });

  it("stops the game, the speech and the microphone on stop()", async () => {
    await start();
    game.stop();
    await vi.advanceTimersByTimeAsync(BUZZER_MS);
    await settle();
    expect(fake.speechStopped).toBe(true);
    expect(fake.micClosed).toBe(true);
    expect(fake.fetchExpected).not.toHaveBeenCalled();
    expect(turn()).toEqual({ kind: "buzzersOpen" });
    expect(game.getSnapshot().screen).toBe("game");
  });
});

describe("the multiplayer rules", () => {
  it("read the chances, the points and the threshold from the constants, in a few sentences", () => {
    const rules = multiplayerRulesSpeech();
    expect(rules).toContain(speechT("multiplayer.rules.keys", { count: START_CHANCES }));
    expect(rules).toContain(`daje ${POINTS_RIGHT} punktów`);
    expect(rules).toContain(`zbierze ${RIGHT_TO_CHOOSE} dobre odpowiedzi`);
    expect(rules).toContain(`dostaje ${POINTS_SELF_CHOSEN} punktów`);
    expect(rules).toContain("na siebie");
    expect(rules).toContain("przeciwnik");
    expect(rules.length).toBeLessThanOrEqual(1000); // the server's MAX_TTS_CHARS
  });

  it("show the same rules as bullet points", () => {
    const items = multiplayerRulesItems(i18n.t);
    expect(items).toHaveLength(6);
    expect(items[0]).toBe(`Każdy gracz ma swój klawisz (na kafelku) i ${START_CHANCES} szanse (zielone lampki)`);
    expect(items[2]).toContain(`${POINTS_RIGHT} pkt`);
    expect(items[3]).toContain(`${RIGHT_TO_CHOOSE} dobre odpowiedzi`);
    expect(items[4]).toContain(`${POINTS_SELF_CHOSEN} pkt`);
  });
});

describe("choosing helpers", () => {
  const game = newGame(NAMES, 10);

  it("tell the chooser to name a player, or the opponent when two players are left", () => {
    expect(chooseInstruction(game, 0, false)).toBe(speechT("multiplayer.choose", { name: "Ala" }));
    const two = { ...game, players: game.players.map((p, i) => (i === 2 ? { ...p, chances: 0 } : p)) };
    expect(chooseInstruction(two, 0, false)).toBe(speechT("multiplayer.chooseOpponent", { name: "Ala" }));
  });

  it("say the rule as well when choosing switches on from the buzzers", () => {
    expect(chooseInstruction(game, 0, true)).toBe(speechT("multiplayer.chooseSwitched", { name: "Ala" }));
    const two = { ...game, players: game.players.map((p, i) => (i === 2 ? { ...p, chances: 0 } : p)) };
    expect(chooseInstruction(two, 0, true)).toBe(speechT("multiplayer.chooseSwitchedOpponent", { name: "Ala" }));
  });

  it("send every player with their number and whether they are out", () => {
    const out = { ...game, players: game.players.map((p, i) => (i === 1 ? { ...p, chances: 0 } : p)) };
    expect(choicePlayers(out)).toEqual([
      { number: 1, name: "Ala", out: false },
      { number: 2, name: "Bartek", out: true },
      { number: 3, name: "Celina", out: false },
    ]);
  });
});
